"""Sum paid orders by store for one month, using integer cents."""
import csv
import json
from pathlib import Path
import sys

month = sys.argv[1]
totals = {}
with open("orders.csv", encoding="utf-8-sig", newline="") as f:
    for row in csv.DictReader(f):
        if row["state"] == "paid" and row["date"][:7] == month:
            store = row["store"]
            totals[store] = totals.get(store, 0) + int(row["cents"])
with open("calls.txt", "a", encoding="utf8") as f:
    f.write(month + "\n")
body = json.dumps(totals, sort_keys=True, ensure_ascii=False)
Path(f"report-{month}.json").write_text(body, encoding="utf8")
print(body)
