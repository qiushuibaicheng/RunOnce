"""Offline regression checks for this release's recorded evidence. Never calls a model."""
from pathlib import Path
import re
from collections import Counter

from report import generate, rows

HERE = Path(__file__).resolve().parent
ROOT = HERE / "results"


def validate():
    if not __debug__:
        raise RuntimeError("Do not disable evidence checks")
    assert generate(ROOT) == (HERE / "RESULTS.md").read_text(encoding="utf8"), "Regenerate RESULTS.md"
    for doc in HERE.glob("*.md"):
        for link in re.findall(r"\]\(([^#)]+)\)", doc.read_text(encoding="utf8")):
            if "://" not in link:
                assert (HERE / link).exists(), link

    clients = [row for path in ROOT.glob("*.jsonl") for row in rows(path) if "usage" in row]
    rejected = [(r["job"], r["mode"]) for r in clients if not r["passed"]]
    assert len(clients) == 29 and rejected == [("monthly", "mcp")]
    assert all(r["passed"] == all(r["checks"].values()) for r in clients)
    assert all(r["model"] == "gpt-6.3-astra" for r in clients)
    totals = Counter()
    for row in clients:
        totals.update(row["usage"])
    assert (totals["input_tokens"], totals["cached_input_tokens"], totals["output_tokens"]) == (
        3016258, 2844161, 16827)

    for mode in ("direct", "skill"):
        a, b = rows(ROOT / f"author-{mode}.jsonl")
        assert a["scriptHash"] == b["scriptHash"] and a["scriptHash"]
        assert [sum(r["expected"].values()) for r in (a, b)] == [24518060, 29297154]
    first, second = rows(ROOT / "handoff.jsonl")
    assert first["runs"] == 3 and second["runs"] == 1
    assert all(r["ledger"] == 1 and len(r["checks"]) == 8 and r["passed"] for r in (first, second))
    retest, = rows(ROOT / "history-retest.jsonl")
    assert retest["calls"]["mcp.history"] and retest["calls"]["mcp.diagnose"]
    assert not rows(ROOT / "discovery.jsonl")[0]["skill_text_seen"]
    assert rows(ROOT / "inline.jsonl")[0]["skill_text_seen"]

    for i, failed in enumerate([["stop_now"], [], ["bulk_scan"], [], []], 1):
        cases = rows(ROOT / f"jobs-{i}.jsonl")
        assert [r["case"] for r in cases if not r["pass"]] == failed
    assert len(cases) == 57
    assert sum(r.get("outcome") == "failed" for r in cases) == 9
    assert all(r["full"] > r["brief"] for r in cases if "full" in r)
    for i in (1, 2):
        records = rows(ROOT / f"repeat-{i}.jsonl")
        assert len(records) == 16 and all(r["passed"] for r in records)
        for n in (1, 3, 12, 30):
            modes = {r["mode"]: r for r in records if r["n"] == n}
            assert len(modes) == 4
            assert modes["run_each"]["runIds"] == n
            assert modes["run_batch"]["runIds"] == 1
    print("Recorded client, task, handoff and repeated-work evidence verified")


if __name__ == "__main__":
    validate()
