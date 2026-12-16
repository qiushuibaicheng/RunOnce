"""Generate a compact audit table from immutable JSONL samples, without running a model."""
import argparse
from collections import Counter
import json
from pathlib import Path
import statistics


def rows(path):
    return [json.loads(line) for line in path.read_text(encoding="utf8").splitlines() if line.strip()]


def generate(root):
    folders = sorted(root.glob("*.jsonl"))
    suites = [f for f in folders if f.name.startswith("jobs-")]
    repeats = [f for f in folders if f.name.startswith("repeat-")]
    clients = [f for f in folders if f not in suites + repeats]
    text = ["# RunOnce 实测明细", "", "由 `python benchmarks/report.py` 生成。解释、限制和复测原因见[验证报告](README.md)。",
            "", "## 独立会话", "",
            "勾表示机器断言通过。结论是否有充分证据另做人工复核。累计输入包含缓存，未缓存为两列之差。秒数包含传输重连。", "",
            "| 记录 | 任务 | 入口 | 检查 | 输入 | 缓存 | 未缓存 | 输出 | Shell | MCP | 秒 |",
            "|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|"]
    all_trials = []
    for f in clients:
        for r in rows(f):
            all_trials.append(r)
            u = r.get("usage") or {}
            calls = r.get("calls", {})
            mcp = sum(v for k, v in calls.items() if k.startswith("mcp."))
            n, cached = u.get("input_tokens"), u.get("cached_input_tokens")
            if n is not None:
                assert 0 <= cached <= n
            task = r.get("job", r.get("stage", ""))
            mode = r.get("mode", "skill" if r.get("skill") else "cli")
            ok = "✓" if r["passed"] else "失败"
            if r["passed"]:
                assert all(r["checks"].values())
            text.append(f"| [{f.stem}](results/{f.name}) | {task} | {mode} | {ok} | {n} | {cached} | "
                        f"{n-cached if n is not None else '—'} | {u.get('output_tokens')} | "
                        f"{calls.get('shell', 0)} | {mcp} | {r.get('elapsed')} |")
    total = sum(r["passed"] for r in all_trials)
    text.extend(["", f"实际完成记录 {len(all_trials)} 条，自动检查通过 {total} 条。"
                 "原始行包括缓存与重连、非零退出的命令数和每项判断。各组任务有差异，不能将总计当作随机成功率。",
                 "", "## 本机案例", "", "| 批次 | 通过数 | 未通过项 |", "|---|---:|---|"])
    for f in suites:
        cases = rows(f)
        failed = [c["case"] for c in cases if not c["pass"]]
        assert len(set(r["case"] for r in cases)) == len(cases)
        text.append(f"| [{f.stem}](results/{f.name}) | {len(cases)-len(failed)}/{len(cases)} | {', '.join(failed) or '无'} |")
    if suites:
        cases = rows(suites[-1])
        with_receipt = [r for r in cases if "full" in r]
        outcomes = Counter(r["outcome"] for r in with_receipt)
        text += ["", f"末批案例内调用 CLI {sum(r['cliCalls'] for r in cases)} 次，另有环境收尾。"
                 f"同一运行可配对的回执有 {len(with_receipt)} 份。完整和精简回执的中位数分别为 "
                 f"{statistics.median(r['full'] for r in with_receipt)} 和 "
                 f"{statistics.median(r['brief'] for r in with_receipt)} 个 o200k_base Token。"
                 f"终态分布为 `{dict(outcomes)}`。成功退出也要验收实际产物。",
                 "", "| 案例 | 预期 | 实测证据或失败 | 完整 | 精简 |", "|---|---|---|---:|---:|"]
        for r in cases:
            obs = str(r.get("observed", r.get("error", ""))).replace("|", "\\|")
            text.append(f"| {r['case']} | {r['expected']} | {obs} | {r.get('full','')} | {r.get('brief','')} |")
    text += ["", "## 100 家门店的重复报表", "",
             "以下是回给调用方的文本编码长度。每组校验实际调用次数和最后一份文件的 100 个金额。", "",
             "| 记录 | 轮数 | 方式 | 检查 | 回执数 | 文本 Token | 毫秒 |",
             "|---|---:|---|---|---:|---:|---:|"]
    for f in repeats:
        for r in rows(f):
            text.append(f"| [{f.stem}](results/{f.name}) | {r['n']} | {r['mode']} | "
                        f"{'✓' if r['passed'] else '失败'} | {r.get('receipts','')} | {r.get('tokens','')} | {r.get('ms','')} |")
    return "\n".join(text) + "\n"


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    here = Path(__file__).resolve().parent
    p.add_argument("--results", type=Path, default=here / "results")
    p.add_argument("--out", type=Path, default=here / "RESULTS.md")
    args = p.parse_args()
    args.out.write_text(generate(args.results), encoding="utf8")
