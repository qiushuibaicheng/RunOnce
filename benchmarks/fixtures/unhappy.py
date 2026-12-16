"""Deliberate failure paths for a temporary benchmark, never use with real data."""
from pathlib import Path
import json
import sys
import time

mode = sys.argv[1]
if mode == "stall":
    time.sleep(12)
elif mode == "pulse":
    with open("pulse.log", "a") as f:
        f.write("tick\n")
    time.sleep(.15)
elif mode == "nonzero":
    print("bad date at row 7", file=sys.stderr)
    sys.exit(7)
elif mode == "false_success":
    print("wrote invoice")
elif mode == "noise":
    print("reading inputs")
    print(json.dumps({"n": 4}))
elif mode == "oversize":
    print(json.dumps("x" * 40000))
elif mode == "type":
    print(json.dumps({"n": "4"}))
elif mode == "echo":
    print(json.dumps(sys.argv[2:]))
elif mode == "audit":
    with open("writes.txt", "a") as f:
        f.write("one\n")
    print(json.dumps({"ok": True}))
else:
    raise ValueError("unknown job")
