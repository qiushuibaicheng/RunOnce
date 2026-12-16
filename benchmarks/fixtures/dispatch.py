"""A tiny picking desk. State and counters live only in the benchmark directory."""
import json
import os
from pathlib import Path
import sys
import time

name = sys.argv[1]
if name in ("packing", "labels"):
    other = "labels" if name == "packing" else "packing"
    Path(name + ".ready").touch()
    end = time.monotonic() + 4
    while not Path(other + ".ready").exists():
        if time.monotonic() > end:
            raise RuntimeError("missing parallel worker")
        time.sleep(.05)
elif name == "reject":
    print("incomplete shipping address", file=sys.stderr)
    sys.exit(8)
elif name == "ship":
    with open("sent.log", "a") as f:
        print("shipped", file=f)
elif name == "env":
    print(json.dumps([os.getenv("RO_SITE"), os.getenv("RO_PARENT")]))
    sys.exit(0)
elif name == "delay":
    Path("delay.ready").touch()
    time.sleep(1)
elif name == "retry" and not Path("approved").exists():
    print("missing approval fixture", file=sys.stderr)
    sys.exit(9)
with open(name + ".log", "a") as log:
    print("executed", file=log)
print(name)
