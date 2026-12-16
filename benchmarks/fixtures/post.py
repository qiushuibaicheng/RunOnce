"""Local simulation of a lost acknowledgement AFTER durable commit."""
import sqlite3
import sys

with sqlite3.connect("book.db") as db:
    db.execute("CREATE TABLE IF NOT EXISTS ledger(tx TEXT, cents INTEGER)")
    db.execute("INSERT INTO ledger VALUES(?,?)", ("TX-801", 5900))
print("TX-801 acknowledgement timed out", file=sys.stderr)
sys.exit(23)
