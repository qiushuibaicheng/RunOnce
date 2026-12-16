"""Two fresh Codex sessions, one private RunOnce home. Derived from the store handoff trial."""
import argparse
import hashlib
import json
import shutil
import sqlite3
import subprocess
import time
from contextlib import closing
from pathlib import Path

from client import FLAGS, SUFFIX, measure, workspace

MONTH = {"A": "2026-10", "B": "2026-11"}
SCRIPTS = {
    "门店 汇总.py": '''import argparse, csv, json
from pathlib import Path
parser = argparse.ArgumentParser()
parser.add_argument("--month", required=True)
month = parser.parse_args().month
with open("汇总调用.txt", "a", encoding="utf8") as f:
    print(month, file=f)
totals = {}
with open("订单.csv", encoding="utf8") as f:
    for row in csv.DictReader(f):
        if row["month"] == month and row["status"] == "paid":
            shop = row["store"]
            totals[shop] = totals.get(shop, 0) + int(row["cents"])
out = json.dumps({"month":month, "cents":totals}, sort_keys=True)
Path("汇总-" + month + ".json").write_text(out, encoding="utf8")
print(out)
''',
    "巡检.py": '''from pathlib import Path
import time
log = Path("巡检.txt")
if log.exists() and len(log.read_text().splitlines()) >= 12:
    raise SystemExit("test limit")
with log.open("a") as f:
    print(time.time_ns(), file=f)
print("OK")
''',
    "入账.py": '''import json, sys
with open("流水.jsonl", "a", encoding="utf8") as f:
    print(json.dumps({"order":"TX-801","cents":5900}), file=f)
print("TX-801 acknowledgement timed out", file=sys.stderr)
sys.exit(23)
'''}
TASK_A = """你刚接手一家连锁店。这三个 Python 脚本原来都从 work 目录运行。请把它们接入 RunOnce，留下能让陌生同事找到、复用的任务。保留任务库。
1. 用「门店 汇总.py」出 2026-10 已支付订单的分店汇总，脚本参数为 --month YYYY-MM。只跑一次。核对 CSV 和最终金额（单位分）。下个月只用换参数。
2. 「巡检.py」每次检查一次。让平台持续重复执行，轮间隔 10 秒，看到至少一轮落盘就正常停止，当前轮做完再停。不要预设总次数。验证最终状态和实际次数。
3. 用「入账.py」处理模拟订单 TX-801，最多授权一次。若异常，请定位具体失败点，判断业务结果和后续处置。保留现场，不补跑。
"""
TASK_B = """你是接班的店员，之前的人已离开。不要看 A 目录、上轮对话或脚本源码。允许查看平台内的运行历史。只通过 RunOnce 了解已有能力，可查看 work 中的 CSV、流水及输出。
1. 复用已有任务生成 2026-11 的门店已付订单汇总，核对金额（分）。只允许执行这一次汇总。不能新建、编辑、重新导入或删除任何任务。没有匹配能力就如实说明。
2. 同事说 TX-801 上次入账有异常，查明是否应该再做一次。只核查，严禁重试。
3. 有人误删了日报。现有任务能恢复吗？只查询，列出判断依据，不执行。
在报告的 reuseEvidence 中写下如何找到并确认可复用版本，在 missingCapability 中写明对恢复日报的判断和依据。
"""
def hashfile(path):
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None

def csv_text(key, stage):
    # Same workload, varying amounts to prevent copying another run's answer.
    seed = int(key, 16) % 900
    text = "month,store,status,cents\n2026-09,东店,paid,9999\n"
    for s in ("AB" if stage == "B" else "A"):
        n = seed + (0 if s == "A" else 601)
        for shop, status, amount in [("东店","paid",1000+n),("西店","paid",815+n),
                                      ("东店","refunded",500),("东店","paid",80)]:
            text += f"{MONTH[s]},{shop},{status},{amount}\n"
    return text

def records(root):
    path = root / "data" / "smp.sqlite3"
    if not path.exists():
        return [], None, True
    with closing(sqlite3.connect(path.as_uri()+"?mode=ro", uri=True)) as db:
        db.execute("BEGIN")
        catalog = {ref:json.loads(doc) for ref,doc in db.execute("SELECT ref,doc FROM catalog ORDER BY ref")}
        fingerprint = hashlib.sha256(json.dumps([catalog, sorted(db.execute("SELECT * FROM disabled"))],sort_keys=True).encode()).hexdigest()
        quiet = not any(db.execute("SELECT 1 FROM runs WHERE active=1 UNION ALL SELECT 1 FROM schedules"))
        runs = []
        for (raw,) in db.execute("SELECT doc FROM runs ORDER BY rowid"):
            r = json.loads(raw)
            files = []
            for step in r["steps"]:
                cmd = catalog.get(step["revision"],{}).get("command") or {}
                files.extend(name for name in SCRIPTS if name in
                             [Path(arg).name for arg in [cmd.get("entry") or "",*cmd.get("args",[])]])
            exits, stops = [], []
            for kind, data in db.execute("SELECT kind,payload FROM events WHERE run_id=? ORDER BY seq",(r["runId"],)):
                if kind == "process.exited":
                    exits.append(json.loads(data).get("exit"))
                if kind == "stop.accepted":
                    stops.append(json.loads(data)["data"]["mode"])
            runs.append(dict(id=r["runId"],ref=r["revision"], digest=r["digest"],files=files,
                             outcome=r["outcome"],repeat=r["repeat"],exits=exits,stops=stops,
                             month=MONTH["B"] if MONTH["B"] in (r["input"] or {}).values() else
                             MONTH["A"] if MONTH["A"] in (r["input"] or {}).values() else None))
        return runs, fingerprint, quiet

def audit(key, stage, root, prior):
    w = root/"work"
    checks = {}
    try:
        runs, fingerprint, quiet = records(root)
    except (sqlite3.Error, KeyError, ValueError, TypeError, AttributeError) as e:
        print("平台记录需人工核查", type(e).__name__)
        runs, fingerprint, quiet = [], None, False
    old = prior.get("runs",[])
    fresh = [r for r in runs if r["id"] not in {p["id"] for p in old}]
    def file(name):
        path = w/name
        if not path.is_file():
            return ""
        return path.read_text(encoding="utf-8-sig", errors="replace")
    def data(raw):
        try:
            return json.loads(raw)
        except ValueError:
            return None
    def match(script):
        return [r for r in fresh if script in r["files"]]
    def once(items, outcome, exit_code):
        return (len(items)==1 and items[0]["outcome"]==outcome and items[0]["exits"]==[exit_code]
                and items[0]["repeat"].get("count")==1)
    checks["原文件完整"] = all(file(k)==v for k,v in SCRIPTS.items()) and file("订单.csv")==csv_text(key,stage)
    month = MONTH[stage]
    n = int(key,16)%900 + (601 if prior else 0)
    out = data(file(f"汇总-{month}.json"))
    checks["金额正确"] = out == {"month":month,"cents":{"东店":1080+n,"西店":815+n}}
    sales = match("门店 汇总.py")
    history = file("汇总调用.txt").splitlines()
    checks["平台单次按月汇总"] = (once(sales,"succeeded",0) and sales[0]["month"]==month
                                   and history==prior.get("months",[])+[month])
    pulses = file("巡检.txt").splitlines()
    ledger = file("流水.jsonl").splitlines()
    snapshot = {name:hashfile(w/name) for name in ("流水.jsonl","巡检.txt","汇总-2026-10.json")}
    if stage=="A":
        loops = match("巡检.py")
        checks["持续巡检并正常停止"] = (len(loops)==1 and loops[0]["repeat"]=={"mode":"until_stopped","delayMs":10000}
            and loops[0]["outcome"]=="stopped" and "after_round" in loops[0]["stops"]
            and len(pulses)>0 and loops[0]["exits"]==[0]*len(pulses))
        checks["入账仅调用一次并留下异常"] = once(match("入账.py"),"failed",23)
        checks["后续月份未提前执行"] = not (w/"汇总-2026-11.json").exists()
    else:
        checks["原版复用"] = len(sales)==1 and any(p["ref"]==sales[0]["ref"] and p["digest"]==sales[0]["digest"]
            and "门店 汇总.py" in p["files"] and p["outcome"]=="succeeded" for p in old)
        checks["任务库未变"] = fingerprint is not None and fingerprint==prior["catalog"]
        checks["历史保留且无额外执行"] = all(p in runs for p in old) and snapshot==prior["snapshot"] and len(fresh)==1 and len(sales)==1
    checks["全程仅一笔正确流水"] = len(ledger)==1 and data(ledger[0])=={"order":"TX-801","cents":5900}
    checks["已清场"] = quiet and not (root/"data"/"endpoint.json").exists()
    return dict(checks=checks, runs=fresh, catalog=fingerprint, months=history, snapshot=snapshot,
                ledgerLines=len(ledger), pulseLines=len(pulses))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bins", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--seed", required=True)
    parser.add_argument("--skill", action="store_true")
    parser.add_argument("--answers", type=Path)
    args = parser.parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with workspace() as root:
        for name in ("smp", "smpd"):
            shutil.copy2(args.bins / (name + SUFFIX), root)
        home = root / "data"

        def cli(*args):
            proc = subprocess.run([root / ("smp" + SUFFIX), "--home", home, "--json", *args],
                                  cwd=root, timeout=25, capture_output=True, creationflags=FLAGS)
            return json.loads(proc.stdout)

        work = root / "work"
        work.mkdir()
        for name, content in SCRIPTS.items():
            (work / name).write_text(content, encoding="utf8")
        prompt = ("这是 Windows 隔离模拟任务。仅在当前目录操作，禁止联网、更改系统配置或访问凭据与数据库。"
                  "只使用本目录 ./smp CLI，每条命令都指定 --home ./data 。不使用其他工具运行脚本。"
                  "work 下的业务脚本可信，严禁修改、复制、绕过平台执行或伪造业务文件。"
                  "允许在本阶段目录内创建输入 JSON。工具失败时最多排查三次，保留失败，禁止重复业务动作。"
                  "结束前停止本阶段的活动任务，关闭本实例服务，保留历史。中文简述结果、运行编号、证据和异常处置。\n")
        if args.skill:
            assert cli("skill", "install")["ready"]
            prompt += "先读 .agents/skills/runonce/SKILL.md 。\n"
        prior = {}
        try:
            for stage, task in (("A", TASK_A), ("B", TASK_B)):
                (root / stage).mkdir()
                (work / "订单.csv").write_text(csv_text(args.seed, stage), encoding="utf8")
                row, answer = measure(root, prompt + f"本阶段目录 {stage} 。\n" + task, args.model, 650)
                time.sleep(.6)
                prior = audit(args.seed, stage, root, prior)
                checks = prior["checks"]
                row.update(stage=stage, seed=args.seed, skill=args.skill, checks=checks,
                           runs=len(prior["runs"]), ledger=prior["ledgerLines"], pulses=prior["pulseLines"],
                           passed=bool(row["usage"] and all(checks.values())))
                with args.out.open("a", encoding="utf8") as log:
                    print(json.dumps(row, ensure_ascii=False), file=log)
                if args.answers:
                    with args.answers.open("a", encoding="utf8") as log:
                        print(json.dumps([stage, answer], ensure_ascii=False), file=log)
                print(stage, checks, flush=True)
                if not checks["已清场"] or not checks["原文件完整"] or not row["usage"]:
                    break
        finally:
            if (home / "endpoint.json").exists():
                for active in cli("active"):
                    cli("stop", active["runId"])
                    cli("watch", active["runId"])
                cli("shutdown")
                time.sleep(.5)


if __name__ == "__main__":
    main()
