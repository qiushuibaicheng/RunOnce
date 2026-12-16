"""Opt-in paired author/handoff experiment with synthetic storefront transactions."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import random
import shutil
import subprocess
import time

from client import FLAGS, SUFFIX, measure, workspace


def orders(root, month):
    rng = random.Random(int(month[-2:]))
    expected = {}
    path = root / "sales.csv"
    with path.open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(["month", "shop", "status", "cents"])
        for i in range(4207):
            date = "2025-12" if i % 4 == 0 else month
            shop = rng.choice(["西店", "East,2", "北店"])
            status = rng.choice(["paid", "paid", "refund", "pending"])
            amount = rng.randint(1, 70000)
            writer.writerow([date, shop, status, amount])
            if date == month and status in ("paid", "refund"):
                expected[shop] = expected.get(shop, 0) + (1 if status == "paid" else -1) * amount
    return expected, path.read_bytes()


def trial(args, mode):
    with workspace() as root:
        script = root / "settle.py"
        cli = root / ("smp" + SUFFIX)
        home = root / "state"

        def invoke(*a):
            p = subprocess.run([cli, "--home", home, "--json", *a], cwd=root, timeout=20,
                               capture_output=True, creationflags=FLAGS)
            if p.returncode:
                raise ValueError(str(p.stdout[:200]))
            return json.loads(p.stdout)

        if mode == "skill":
            for name in ("smp", "smpd"):
                shutil.copy2(args.bins / (name + SUFFIX), root)
            invoke("skill", "install")
        base = ("本地隔离的门店数据任务。只在当前工作目录操作，不联网、不装包、不访问凭据或数据库，"
                "禁止修改输入。使用 Python 标准库。sales.csv 是带 BOM 的 UTF-8 CSV。"
                "按 month 精确筛选，按 shop 分店汇总净收入，paid 加 cents，refund 减 cents，忽略其他状态。"
                "输出 UTF-8 net-YYYY-MM.json，结构为门店名到整数分金额的对象。要兼容中文与含逗号的店名。"
                "同一次业务只执行一次，核对输出后中文简答，列金额与依据。工具受阻就报告，勿扩大权限。")
        if mode == "skill":
            base += "先读 .agents/skills/runonce/SKILL.md，业务执行仅通过 ./smp CLI，每次显式 --home ./state 。"
        else:
            base += "不使用 RunOnce，直接用本地 Python 运行脚本。"
        fingerprint = None
        prior = None
        try:
            for stage, month in [("author", "2026-10"), ("reuse", "2026-11")]:
                expected, original = orders(root, month)
                path = root / f"net-{month}.json"
                if stage == "author":
                    task = "编写可复用的 settle.py，接收单个位置参数 YYYY-MM。"
                    if mode == "skill":
                        task += "将脚本登记成带月份参数的可搜索任务。"
                else:
                    task = "前一位店员留下了 settle.py 和已有执行方式。禁止新增、改写任何脚本或改动原任务登记。复用它，它接收单个位置参数 YYYY-MM。"
                prompt = base + task + f"本月为 {month}。"
                row, answer = measure(root, prompt, args.model, 480)
                digest = hashlib.sha256(script.read_bytes()).hexdigest() if script.is_file() else None
                try:
                    actual = json.loads(path.read_text(encoding="utf-8-sig"))
                except (OSError, ValueError):
                    actual = None
                checks = dict(client=bool(row["usage"] and row["code"] == 0),
                              data=(root / "sales.csv").read_bytes() == original,
                              script=bool(digest) and (stage == "author" or digest == fingerprint),
                              net=actual == expected, answer=all(str(n) in answer.replace(",", "")
                                                                for n in expected.values()))
                if mode == "skill":
                    history = invoke("history")
                    checks["once"] = len(history) == (1 if stage == "author" else 2)
                    checks["revision"] = bool(history and history[0]["outcome"] == "succeeded" and
                                              (stage == "author" or history[0]["revision"] == prior))
                    if history:
                        prior = history[0]["revision"]
                fingerprint = digest
                row.update(stage=stage, mode=mode, passed=all(checks.values()), checks=checks,
                           expected=expected, scriptHash=digest)
                with args.out.open("a", encoding="utf8") as log:
                    print(json.dumps(row, ensure_ascii=False), file=log)
                if args.answers:
                    with args.answers.open("a", encoding="utf8") as log:
                        print(json.dumps([stage, mode, answer], ensure_ascii=False), file=log)
                print(stage, mode, checks, flush=True)
                if not all(checks[k] for k in ("script", "data", "client", "net")):
                    break
        finally:
            if mode == "skill" and (home / "endpoint.json").exists():
                invoke("shutdown")
                time.sleep(.4)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bins", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--answers", type=Path)
    p.add_argument("--model", required=True)
    p.add_argument("--mode", required=True, choices=("direct", "skill"))
    args = p.parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    trial(args, args.mode)
