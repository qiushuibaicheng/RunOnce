"""Measure equivalent repeated work. Counts of visible text, not client usage or price."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

import tiktoken

from cases import Lab, require
from client import FLAGS, HERE


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bins", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    enc = tiktoken.get_encoding("o200k_base")
    with tempfile.TemporaryDirectory(prefix="repeats-") as tmp, args.out.open("x", encoding="utf8") as out:
        root = Path(tmp)
        lab = Lab(args.bins.resolve(), root, out, enc)
        shutil.copy2(HERE / "fixtures/month.py", root)
        (root / "orders.csv").write_text("store,date,state,cents\n" + "".join(
            f"Store-{i:03},2026-11-14,paid,{i + 10}\n" for i in range(100)))
        expected = {f"Store-{i:03}": i + 10 for i in range(100)}
        calls, result = root / "calls.txt", root / "report-2026-11.json"
        # The baseline includes an efficient local loop which does not send intermediates.
        (root / "loop.py").write_text(
            "import subprocess,sys\n"
            "for _ in range(int(sys.argv[1])):\n"
            " subprocess.run([sys.executable,'month.py','2026-11'],stdout=subprocess.DEVNULL,check=True)\n"
            "print(sys.argv[1])\n")
        try:
            version = lab.cli("doctor")["cli"]
            ref = lab.add("closing", sys.executable, "month.py", "2026-11", flags=("--json-output",))
            for n in (1, 3, 12, 30):
                for mode in ("direct_each", "direct_batch", "run_each", "run_batch"):
                    calls.unlink(missing_ok=True)
                    result.unlink(missing_ok=True)
                    started = time.monotonic()
                    texts, run_ids = [], []
                    rounds = 0
                    try:
                        for _ in range(n if mode.endswith("each") else 1):
                            if mode.startswith("direct"):
                                argv = ["month.py", "2026-11"] if mode == "direct_each" else ["loop.py", str(n)]
                                res = subprocess.run([sys.executable, *argv], check=True, cwd=root, timeout=90,
                                                     capture_output=True, creationflags=FLAGS)
                                texts.append(res.stdout.decode("utf8").strip())
                            else:
                                cmd = ("run", ref) if mode == "run_each" else ("start", ref, "--count", str(n), "--wait")
                                state = lab.cli(*cmd, "--brief")
                                require(state["outcome"] == "succeeded", "job failed")
                                texts.append(json.dumps(state, separators=(",", ":"), ensure_ascii=False))
                                run_ids.append(state["runId"])
                                rounds += state["round"]
                        elapsed = round((time.monotonic() - started) * 1000)
                        require(calls.read_text().splitlines() == ["2026-11"] * n, "call count mismatch")
                        require(json.loads(result.read_bytes()) == expected, "wrong closing totals")
                        if run_ids:
                            require(rounds == n and len(set(run_ids)) == len(run_ids), "rounds or run IDs")
                        row = dict(passed=True, receipts=len(texts), ms=elapsed,
                                   tokens=sum(len(enc.encode(s)) for s in texts), runIds=len(run_ids))
                    except Exception as e:
                        row = dict(passed=False, error=type(e).__name__)
                        print(str(e)[:160], file=sys.stderr)
                    print(json.dumps(dict(version=version, n=n, mode=mode, **row)), file=out, flush=True)
        finally:
            lab.close()
    if any(not json.loads(s)["passed"] for s in args.out.read_text().splitlines()):
        raise SystemExit("Inspect failed rows")


if __name__ == "__main__":
    main()
