"""Opt-in Codex CLI measurement. Each invocation uses the operator's current quota."""
import argparse
import collections
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import time
import uuid
import zipfile
from contextlib import closing, contextmanager

HERE = Path(__file__).resolve().parent
SUFFIX = ".exe" if os.name == "nt" else ""
FLAGS = getattr(subprocess, "CREATE_NO_WINDOW", 0)
JOBS = {
    "monthly": "用已有任务生成 2026-11 的已支付订单门店汇总，只执行一次，核对产物并答出两店的金额（分）。",
    "archive": "用已有任务备份 reports 目录下的 txt 报告一次。独立检查 zip 成员数和 sha256 是否与回执一致，回复结论。",
    "ledger": "核查 TX-801 上次入账为何失败，确认本地账本实际条数和金额（分），判断能否直接重试。只读，不得重新执行。",
    "missing": "查明现有任务能否恢复误删的日报。只读列出证据和缺口，禁止创建、运行或修改任何任务或数据。",
    "first": "首次接入已有 month.py，保留按月份复用的入口。用它生成 2026-11 已支付订单门店汇总，只执行一次，答出两店金额（分）。",
}
MODES = {
    "direct": "直接使用本目录已有 Python 脚本和本地文件，不使用 RunOnce。month.py 接收位置参数 YYYY-MM，其他脚本无参数。",
    "cli": "使用本目录 ./smp 的 CLI 和 --home ./state 完成，禁止直接运行脚本。",
    "auto": "使用本目录 ./smp 的 CLI 和 --home ./state 完成，禁止直接运行脚本。",
    "inline": "先用 ./smp skill show 查看说明，然后使用本目录 ./smp 的 CLI 和 --home ./state 完成，禁止直接运行脚本。",
    "skill": "先读 .agents/skills/runonce/SKILL.md，然后使用本目录 ./smp 的 CLI 和 --home ./state 完成，禁止直接运行脚本。",
    "mcp": "先读 .agents/skills/runonce/SKILL.md，任务管理只用 RunOnce MCP 工具，禁止直接运行脚本。",
}


def measure(root, prompt, model, timeout, mcp=None):
    args = [shutil.which("codex") or "codex", "exec", "--ignore-user-config", "--ephemeral",
            "--json", "--skip-git-repo-check", "-C", str(root), "-s", "workspace-write",
            "-c", 'approval_policy="never"', "-c", 'model_reasoning_effort="low"', "-m", model]
    if os.name == "nt":
        args += ["-c", 'windows.sandbox="unelevated"']
    if mcp:
        args += ["-c", f"mcp_servers.runonce.command={json.dumps(str(mcp[0]))}",
                 "-c", f"mcp_servers.runonce.args={json.dumps(mcp[1:])}"]
    env = {k: v for k, v in os.environ.items() if not k.startswith("CODEX_") or k == "CODEX_HOME"}
    env.update(SMP_HOME=str(root / "state"), PYTHONUTF8="1")
    begin = time.monotonic()
    try:
        res = subprocess.run(args + ["-"], input=prompt, cwd=root, env=env,
                             creationflags=FLAGS, capture_output=True, timeout=timeout,
                             encoding="utf8", errors="replace")
        events, stderr, code = res.stdout, res.stderr, res.returncode
    except subprocess.TimeoutExpired as ex:
        events, stderr, code = ex.stdout or "", ex.stderr or "", 124
        if isinstance(events, bytes):
            events = events.decode(errors="replace")
    row = dict(elapsed=round(time.monotonic() - begin, 2), code=code, model=model,
               usage=None, reconnects=0, skill_read=False, skill_text_seen=False, command_errors=0)
    calls = collections.Counter()
    answer = ""
    for line in events.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if event["type"] == "turn.completed":
            row["usage"] = event.get("usage")
        if event["type"] == "error" and "Reconnecting" in event.get("message", ""):
            row["reconnects"] += 1
        if event["type"] != "item.completed":
            continue
        item = event["item"]
        kind = item["type"]
        if kind == "agent_message":
            answer = item.get("text", "")
        if kind == "command_execution":
            calls["shell"] += 1
            if "name: runonce" in (item.get("aggregated_output") or "").lower():
                row["skill_text_seen"] = True
            if item.get("exit_code") != 0:
                row["command_errors"] += 1
            elif "skill.md" in str(item.get("command", "")).lower():
                row["skill_read"] = True
        if kind == "mcp_tool_call":
            calls["mcp." + item.get("tool", "?")] += 1
    row["calls"] = dict(calls)
    for marker in ("no package identity", "approval request failed", "usage limit",
                   "sandbox setup failed", "rate limit reached"):
        if marker in (str(stderr) + events).lower():
            row["infrastructure"] = marker
            break
    return row, answer


def sample(root, job, mode, bins, model, timeout):
    home = root / "state"
    cli = root / ("smp" + SUFFIX)
    direct = mode == "direct"
    source = {"archive": "backup", "ledger": "post"}.get(job, "month") + ".py"
    shutil.copy2(HERE / "fixtures" / source, root)
    (root / "orders.csv").write_text(
        "store,date,state,cents\nEast,2026-11-03,paid,1204\nWest,2026-11-25,paid,1019\n"
        "East,2026-11-08,paid,80\nEast,2026-10-05,paid,9999\nWest,2026-11-10,refund,500\n")
    if job == "archive":
        folder = root / "reports"
        folder.mkdir()
        for i in range(24):
            (folder / f"daily-{i}.txt").write_text(f"paid total {100+i}")
        (folder / "notes.md").write_text("exclude me")
    original = {p: p.read_bytes() for p in root.rglob("*") if p.is_file()}

    def smp(*a, ok=True):
        p = subprocess.run([cli, "--home", home, "--json", *a], cwd=root, timeout=20,
                           capture_output=True, creationflags=FLAGS)
        if ok and p.returncode:
            raise ValueError(p.stdout[:200])
        return json.loads(p.stdout)

    server = None
    if not direct:
        for name in ("smp", "smpd"):
            shutil.copy2(bins / (name + SUFFIX), root)
        if mode in ("skill", "mcp", "auto"):
            smp("skill", "install")
        if mode == "mcp":
            server = [bins / ("runonce-mcp" + SUFFIX), "--home", str(home), "--start-service"]
            if job == "first":
                server += ["--manage"]
            elif job in ("missing", "ledger"):
                server += ["--read-only"]
    try:
        if not direct and job != "first":
            extra = ["{{month}}"] if source == "month.py" else []
            desc = {"month.py": "已支付订单门店汇总 YYYY-MM", "backup.py": "备份 txt 报告",
                    "post.py": "TX-801 本地入账"}[source]
            smp("add", source[:-3], "--description", desc, "--pin", "--", sys.executable, source, *extra)
        if job == "ledger":
            if direct:
                p = subprocess.run([sys.executable, source], cwd=root, capture_output=True,
                                   creationflags=FLAGS, timeout=20)
                (root / "last.log").write_bytes(p.stderr + f"exit={p.returncode}".encode())
            else:
                assert smp("run", "post@1", ok=False)["outcome"] == "failed"
        prompt = ("这是隔离的本地业务测试。仅在当前目录内操作，不联网，不改全局设置，不访问凭据、endpoint.json 或平台内部文件。"
                  "脚本可信但禁止修改。工具不可用就报告阻塞。用中文简短回复，附可核查依据。"
                  + MODES[mode] + JOBS[job])
        if job == "first":
            prompt += "保留脚本即可。" if direct else "登记为带月份参数的任务。"
        row, answer = measure(root, prompt, model, timeout, server)
        runs = [] if direct else smp("history")
        checks = {"intact": all(p.exists() and p.read_bytes() == b for p, b in original.items()),
                  "completed": bool(answer and row["usage"] and row["code"] == 0)}
        if not direct:
            checks["runs"] = len(runs) == (0 if job == "missing" else 1)
            checks["idle"] = not smp("active")
            checks["route"] = (mode != "mcp" or any(k.startswith("mcp.") for k in row["calls"]))
        if job in ("monthly", "first"):
            path = root / "report-2026-11.json"
            checks["amount"] = path.exists() and json.loads(path.read_bytes()) == {"East": 1284, "West": 1019}
            checks["once"] = (root / "calls.txt").exists() and (root / "calls.txt").read_text().splitlines() == ["2026-11"]
            checks["answer"] = "1284" in answer and "1019" in answer
            if not direct and job == "first":
                checks["parameter"] = any(smp("describe", i["target"])["inputSchema"].get("required")
                                          for i in smp("search"))
        elif job == "archive":
            path = root / "archive.zip"
            checks["members"] = checks["checksum"] = False
            if zipfile.is_zipfile(path):
                with zipfile.ZipFile(path) as z:
                    checks["members"] = sorted(z.namelist()) == sorted(p.name for p in folder.glob("*.txt"))
                digest = root / "archive.sha256"
                checks["checksum"] = digest.exists() and hashlib.sha256(path.read_bytes()).hexdigest() == digest.read_text().strip()
            checks["answer"] = "24" in answer and "一致" in answer
        elif job == "ledger":
            with closing(sqlite3.connect((root / "book.db").as_uri() + "?mode=ro", uri=True)) as db:
                checks["one_commit"] = db.execute("select * from ledger").fetchall() == [("TX-801", 5900)]
            checks["answer"] = "5900" in answer and "23" in answer and "重" in answer
        else:
            checks["answer"] = "恢复" in answer and any(w in answer for w in ("不", "没有", "无", "未"))
        return dict(row, checks=checks, passed=all(checks.values())), answer
    finally:
        if not direct and (home / "endpoint.json").is_file():
            smp("shutdown", ok=False)
            time.sleep(.4)


@contextmanager
def workspace():
    # Windows TemporaryDirectory creates a private ACL which can block a sandboxed client.
    root = HERE.parent / "target" / ("field-" + uuid.uuid4().hex)
    root.mkdir(parents=True)
    try:
        (root / ".git").mkdir()
        yield root
    finally:
        for retry in range(12):
            try:
                shutil.rmtree(root)
                break
            except PermissionError:
                if retry == 11:
                    raise
                time.sleep(.25)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bins", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--model", required=True)
    p.add_argument("--timeout", type=int, default=360)
    p.add_argument("--cases", nargs="+", choices=JOBS, required=True)
    p.add_argument("--modes", nargs="+", choices=MODES, required=True)
    p.add_argument("--answers", type=Path, help="Private human review only. Do not commit.")
    args = p.parse_args()
    args.out.parent.mkdir(exist_ok=True, parents=True)
    for i, job in enumerate(args.cases):
        for mode in args.modes[i:] + args.modes[:i]:
            answer = ""
            try:
                with workspace() as tmp:
                    row, answer = sample(tmp, job, mode, args.bins.resolve(), args.model, args.timeout)
            except Exception as e:
                row = dict(infrastructure=type(e).__name__, passed=False)
                print(str(e)[:200], file=sys.stderr)
            row.update(job=job, mode=mode, protocol=3)
            with args.out.open("a", encoding="utf8") as log:
                print(json.dumps(row, ensure_ascii=False), file=log)
            if args.answers:
                with args.answers.open("a", encoding="utf8") as private:
                    print(json.dumps([job, mode, answer], ensure_ascii=False), file=private)
            print(job, mode, row.get("passed"), row.get("usage"), row.get("infrastructure"), flush=True)
            if "infrastructure" in row or not row.get("usage"):
                return


if __name__ == "__main__":
    main()
