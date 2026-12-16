"""Small office file jobs, operating only in the sample directory."""
import csv
import hashlib
import json
from pathlib import Path
import re
import sys
import zipfile


def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def documents():
    # Missing relative links, ignoring web URLs and page anchors.
    missing = []
    for path in Path("docs").rglob("*.md"):
        for href in re.findall(r"\]\(([^)]+)\)", path.read_text(encoding="utf8")):
            name = href.split("#", 1)[0]
            if name and "://" not in name and not (path.parent / name).is_file():
                missing.append(name)
    return sorted(missing)


def duplicate():
    groups = {}
    for path in Path("photos").glob("*"):
        if path.is_file():
            groups.setdefault(digest(path), []).append(path.name)
    return sorted(sorted(names) for names in groups.values() if len(names) > 1)


def zip_check():
    with zipfile.ZipFile("archive.zip") as z:
        if z.testzip() or digest(Path("archive.zip")) != Path("archive.sha256").read_text().strip():
            raise ValueError("checksum mismatch")
        return sorted(z.namelist())


def invoice():
    import openpyxl
    book = openpyxl.load_workbook("invoices.xlsx", read_only=True, data_only=True)
    try:
        return sum(cents for _, cents, paid in book.active.iter_rows(min_row=2, values_only=True) if paid)
    finally:
        book.close()


def trim():
    # Strip BOM, normalize column names and preserve quoted commas.
    with open("incoming.csv", newline="", encoding="utf-8-sig") as src:
        rows = list(csv.DictReader(src))
    with open("clean.csv", "w", encoding="utf8", newline="") as dest:
        writer = csv.writer(dest)
        writer.writerow(["name", "city"])
        writer.writerows((r["Name"].strip(), r["City"].strip()) for r in rows)
    return len(rows)


def summarize():
    records = [json.loads(line) for line in Path("events.jsonl").read_text().splitlines()]
    errors = [r for r in records if r.get("status", 0) >= 500]
    return {"errors": len(errors), "paths": sorted(set(r["path"] for r in errors))}


def reconcile():
    left = json.loads(Path("orders.json").read_text())
    right = json.loads(Path("receipts.json").read_text())
    return {k: [left.get(k), right.get(k)] for k in sorted(left.keys() | right.keys())
            if left.get(k) != right.get(k)}


def release():
    manifest = {p.name: digest(p) for p in sorted(Path("build").glob("*.bin"))}
    Path("manifest.json").write_text(json.dumps(manifest, sort_keys=True))
    return manifest


def clean_preview():
    return sorted(p.name for p in Path("build").glob("*.tmp") if p.is_file())


def redact():
    text = Path("contact.txt").read_text(encoding="utf8")
    redacted = re.sub(r"[\w.+-]+@[\w.-]+", "[email]", text)
    Path("share.txt").write_text(redacted, encoding="utf8")
    return redacted.count("[email]")


def newline():
    changes = 0
    for path in Path("docs").rglob("*.txt"):
        data = path.read_bytes()
        if b"\r\n" in data:
            path.write_bytes(data.replace(b"\r\n", b"\n"))
            changes += 1
    return changes


def large():
    # Aggregate streaming input, return the same result alongside optional raw trace.
    total = 0
    for line in Path("visits.jsonl").read_text().splitlines():
        event = json.loads(line)
        if event["status"] == 503:
            total += 1
        if "--verbose" in sys.argv:
            print(line)
    Path("count.json").write_text(str(total))
    return total


if __name__ == "__main__":
    jobs = (documents, duplicate, zip_check, invoice, trim, summarize,
            reconcile, release, clean_preview, redact, newline, large)
    print(json.dumps({f.__name__: f for f in jobs}[sys.argv[1]]()))
