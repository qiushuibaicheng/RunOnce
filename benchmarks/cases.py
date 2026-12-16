"""Exercise real local jobs and deliberate failures. No model, credentials or network needed
after installing dependencies and caching the o200k_base encoding.
"""
import argparse
from contextlib import closing
import csv
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
import traceback
import zipfile

from client import FLAGS, HERE, SUFFIX


def write(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False), encoding="utf8")
    return path


def require(cond, reason):
    if not cond:
        raise AssertionError(reason)


class Lab:
    def __init__(self, bins, root, out, encoding):
        self.exe = bins / ("smp" + SUFFIX)
        self.root = root
        self.home = root / "state"
        self.out = out
        self.enc = encoding
        self.calls = 0
        self.failures = []
        self.ok = 0
        self.row = {}

    def cli(self, *args, reject=False):
        self.calls += 1
        p = subprocess.run([self.exe, "--json", "--home", self.home, *args], cwd=self.root,
                           capture_output=True, creationflags=FLAGS, timeout=30)
        if (p.returncode != 0) != reject:
            raise AssertionError(f"{args[0]} rc={p.returncode} {(p.stdout + p.stderr)[:240]!r}")
        return json.loads(p.stdout)

    def measure(self, name, expect, func):
        before = self.calls
        start = time.monotonic()
        self.row = {"case": name, "expected": expect}
        try:
            self.row["observed"] = func()
            self.row["pass"] = True
            self.ok += 1
        except Exception as e:
            self.failures.append(name)
            self.row.update({"pass": False, "error": type(e).__name__,
                             "line": traceback.extract_tb(e.__traceback__)[-1].lineno})
            print(name, str(e)[:300], file=sys.stderr)
        self.row["cliCalls"] = self.calls - before
        self.row["ms"] = round(1000 * (time.monotonic() - start))
        print(json.dumps(self.row, ensure_ascii=False), file=self.out, flush=True)

    def add(self, name, *args, flags=()):
        return self.cli("add", name, "--expected", "0", *flags, "--", *args)["revision"]

    def tokens(self, obj):
        return len(self.enc.encode(json.dumps(obj, separators=(",", ":"), ensure_ascii=False),
                                   disallowed_special=()))

    def receipt(self, state):
        brief = self.cli("status", state["runId"], "--brief")
        for k in ("runId", "revision", "round", "phase", "outcome", "cursor"):
            require(brief[k] == state[k], f"changed {k}")
        self.row.update(outcome=state["outcome"], full=self.tokens(state), brief=self.tokens(brief))
        return state

    def run(self, name, *args):
        return self.receipt(self.cli("run", name, *args))

    def error(self, name, *args):
        state = self.receipt(self.cli("run", name, *args, reject=True))
        diag = self.cli("diagnose", state["runId"])
        small = self.cli("diagnose", state["runId"], "--brief")
        for key in ("code", "needsReview", "unknownWrite", "externalEffects", "step", "round"):
            require(small.get(key) == diag.get(key), f"lost diagnosis field {key}")
        require(diag["outcome"] == "failed", "failure not diagnosed")
        self.row.update(diagnosis=diag.get("code"), needsReview=diag.get("needsReview"),
                        diagnosticTokens=self.tokens(diag), briefDiagnosticTokens=self.tokens(small))
        return diag

    def close(self):
        if (self.home / "endpoint.json").exists():
            for job in self.cli("active"):
                self.cli("stop", job["runId"], "--now")
                self.cli("watch", job["runId"], reject=True)
            self.cli("shutdown")
            for _ in range(100):
                if not (self.home / "endpoint.json").exists():
                    time.sleep(.15)
                    return
                time.sleep(.05)


def office(lab):
    root, test, add = lab.root, lab.measure, lab.add
    py = sys.executable
    (root / "docs").mkdir()
    (root / "docs/README.md").write_text("[a](a.md#x) [b](gone.md) [c](https://example.org)")
    (root / "docs/a.md").touch()
    (root / "docs/a.txt").write_bytes(b"one\r\ntwo\r\n")
    (root / "photos").mkdir()
    for i, content in enumerate(("a", "b", "a", "c", "b")):
        (root / f"photos/{i}.jpg").write_text(content)
    (root / "incoming.csv").write_text('\ufeffName,City\n"Li, Wei", Shanghai \n', encoding="utf8")
    (root / "events.jsonl").write_text('{"status":500,"path":"/v1"}\n{"status":204}\n'
                                       '{"status":503,"path":"/v1"}\n')
    write(root / "orders.json", {"a": 10, "b": 25, "d": 90})
    write(root / "receipts.json", {"a": 10, "b": 26, "c": 90})
    (root / "build").mkdir()
    (root / "build/p.bin").write_bytes(b"abc")
    (root / "build/old.tmp").touch()
    (root / "contact.txt").write_text("user@example.org, a+b@example.org")
    (root / "reports").mkdir()
    for i in range(7):
        (root / f"reports/{i}.txt").write_text(f"daily {i}")
    (root / "reports/private.md").write_text("omit")
    (root / "visits.jsonl").write_text("".join(
        json.dumps({"id": i, "status": 503 if i % 5 == 0 else 200}) + "\n" for i in range(350)))
    (root / "before.txt").write_text("old\nretained")
    (root / "after.txt").write_text("new\nretained")
    write(root / "moves.json", [{"sku": "sku1", "delta": x} for x in (120, -19, 1)])
    (root / "amounts.txt").write_text("0.10\n0.20\n-0.01")
    flags = ("--json-output", "--pin")

    def job(name, expected, argv=None, verify=None):
        def execute():
            cmd = argv if argv else (py, "files.py", name)
            ref = add(name, *cmd, flags=flags)
            require(lab.cli("check", ref, "--count", "1")["ready"], "not ready")
            value = lab.run(ref)["detail"]["output"]
            require(value == expected, f"expected {expected}, got {value}")
            if verify:
                require(verify(), "independent artifact check failed")
            return value
        test(name, str(expected), execute)

    def csv_ok():
        with (root / "clean.csv").open(encoding="utf8", newline="") as f:
            return list(csv.reader(f)) == [["name", "city"], ["Li, Wei", "Shanghai"]]

    def sheet():
        import openpyxl
        book = openpyxl.Workbook()
        for row in [["invoice", "cents", "paid"], ["X", 9999, False], ["Y", 500, True], ["Z", 201, True]]:
            book.active.append(row)
        book.save(root / "invoices.xlsx")
        book.close()
        add("invoice", py, "files.py", "invoice", flags=flags)
        actual = lab.run("invoice@1")["detail"]["output"]
        require(actual == 701, "wrong workbook total")
        return actual

    test("invoice", "paid cents 701", sheet)
    job("trim", 1, verify=csv_ok)
    job("documents", ["gone.md"])
    job("duplicate", [["0.jpg", "2.jpg"], ["1.jpg", "4.jpg"]],
        verify=lambda: len(list((root / "photos").iterdir())) == 5)
    job("summarize", {"errors": 2, "paths": ["/v1"]})
    job("reconcile", {"b": [25, 26], "c": [None, 90], "d": [90, None]})
    manifest = {"p.bin": hashlib.sha256(b"abc").hexdigest()}
    job("release", manifest, verify=lambda: json.loads((root / "manifest.json").read_bytes()) == manifest)
    job("clean_preview", ["old.tmp"], verify=lambda: (root / "build/old.tmp").exists())
    job("redact", 2, verify=lambda: (root / "share.txt").read_text() == "[email], [email]")
    job("newline", 1, verify=lambda: (root / "docs/a.txt").read_bytes() == b"one\ntwo\n")
    job("newline_again", 0, (py, "files.py", "newline"))
    job("stock", {"sku1": 102}, ("node", "rollup.js"),
        lambda: json.loads((root / "stock.json").read_bytes()) == {"sku1": 102})
    job("delta", ["new"], ("delta.ps1",))
    job("decimal", .29, ("java", "Totals.java"))

    def archive():
        ref = add("backup", py, "backup.py")
        lab.run(ref)
        with zipfile.ZipFile(root / "archive.zip") as z:
            require(len(z.namelist()) == 7 and z.testzip() is None, "archive contents")
        require(hashlib.sha256((root / "archive.zip").read_bytes()).hexdigest() ==
                (root / "archive.sha256").read_text(), "digest")
        return "7 files, checksum OK"
    test("archive", "7 reports, private notes excluded", archive)
    job("zip_check", [f"{i}.txt" for i in range(7)])

    def tamper():
        (root / "archive.sha256").write_text("0" * 64)
        data = lab.error("zip_check@1")
        require("checksum mismatch" in str(data["processes"]), "missing mismatch")
        return "checksum mismatch"
    test("tamper", "failure after corrupt checksum", tamper)

    def verbose():
        ref = add("verbose", py, "files.py", "large", "--verbose")
        state = lab.run(ref)
        raw = state["detail"]["output"]["stdout"]
        require(int(raw.splitlines()[-1]) == 70 and json.loads((root / "count.json").read_bytes()) == 70,
                "incorrect aggregate")
        lab.row["stdoutTokens"] = lab.tokens(raw)
        return 70
    test("verbose", "70 unavailable responses among 350", verbose)
    job("large", 70, verify=lambda: (root / "count.json").read_text() == "70")


def lifecycle(lab):
    root, test, cli, add = lab.root, lab.measure, lab.cli, lab.add
    py = sys.executable
    (root / "orders.csv").write_text(
        "store,date,state,cents\nEast,2026-11-03,paid,1204\nWest,2026-11-25,paid,1019\n"
        "East,2026-11-08,paid,80\nEast,2026-10-05,paid,9999\nWest,2026-11-10,refund,500\n")
    oct_input = write(root / "oct.json", {"month": "2026-10"})
    nov_input = write(root / "nov.json", {"month": "2026-11"})
    target = "preset:monthly@1"

    def register():
        ref = add("sales", py, "month.py", "{{month}}",
                  flags=("--description", "已支付订单汇总", "--alias", "销售", "--pin", "--json-output"))
        cli("save", "monthly", ref, "--input", oct_input, "--expected", "0",
            "--description", "门店销售月报", "--forever", "--delay-ms", "60000")
        hits = cli("search", "月报")
        require(hits[0]["target"] == target and "2026-10" not in str(hits), "search leak or miss")
        require("month" in cli("describe", target)["inputSchema"]["required"], "required field")
        require(not (root / "calls.txt").exists(), "registration executed script")
        return target
    test("register", "no execution, searchable preset and schema", register)

    def month(input_args, month, amounts, key, count):
        check = cli("check", target, "--count", "1", *input_args)
        require(check["ready"] and check["repeat"]["count"] == 1, "not preflighted")
        result = lab.run(target, *input_args, "--key", key)
        data = json.loads((root / f"report-{month}.json").read_bytes())
        require(data == amounts and result["round"] == 1, "unexpected sales")
        require(len((root / "calls.txt").read_text().splitlines()) == count, "incorrect write count")
        return amounts
    test("preset_once", "override infinite preset, October once",
         lambda: month([], "2026-10", {"East": 9999}, "oct", 1))
    november = lambda: month(["--input", nov_input], "2026-11", {"East": 1284, "West": 1019}, "nov", 2)
    test("next_month", "reuse same revision for November", november)
    test("lost_receipt", "same key, no third write", november)

    def conflict():
        err = cli("run", target, "--input", oct_input, "--key", "nov", reject=True)
        require("KEY" in err["error"] or "IDEMPOTENCY" in err["error"], "wrong rejection")
        require(len((root / "calls.txt").read_text().splitlines()) == 2, "repeat write")
        return err["error"].split()[0]
    test("key_reuse", "different payload refused", conflict)

    def unavailable():
        hits = cli("search", "恢复误删日报")
        require(not hits, "unsafe match")
        return "no matches"
    test("missing", "no recovery capability invented", unavailable)

    def reject_input(data):
        file = write(root / "bad.json", data)
        result = cli("check", "sales@1", "--input", file, reject=True)
        require(result["ready"] is False and result["blockers"], "no blockers")
        return result["blockers"][0]["code"]
    test("omitted", "missing month blocked", lambda: reject_input({}))
    test("wrong_type", "numeric month blocked", lambda: reject_input({"month": 202611}))

    def literal():
        arg = '华东 && a | b "C D" %var% $name'
        file = write(root / "literal.json", {"value": arg})
        ref = add("literal", py, "unhappy.py", "echo", "{{value}}", flags=("--json-output",))
        state = lab.run(ref, "--input", file)
        require(state["detail"]["output"] == [arg], "argument changed")
        return "single exact argument"
    test("literal", "single Unicode argument", literal)

    def interrupted():
        ref = add("charge", py, "post.py")
        diag = lab.error(ref, "--key", "tx801")
        require(diag["needsReview"] and diag["processes"][0]["exit"] == 23 and
                "acknowledgement" in str(diag["processes"]), "incomplete evidence")
        with closing(sqlite3.connect((root / "book.db").as_uri() + "?mode=ro", uri=True)) as db:
            rows = db.execute("select * from ledger").fetchall()
        require(rows == [("TX-801", 5900)], "ledger not reconciled")
        return "exit 23, one local write, 5900 cents, no retry"
    test("commit_no_ack", "diagnose failure after commit, no retry", interrupted)

    def revision():
        cli("remove", "sales")
        require(not cli("check", target, reject=True)["ready"], "preset bypassed disable")
        cli("restore", "sales")
        require(cli("check", target)["ready"], "restore failed")
        return "blocked then restored"
    test("disable_restore", "dependent preset disabled too", revision)

    def drift():
        path = root / "month.py"
        original = path.read_bytes()
        try:
            path.write_bytes(original + b"\n# changed")
            result = cli("check", target, reject=True)
            require(result["blockers"][0]["code"] == "PIN_MISMATCH", "drift missed")
            return "PIN_MISMATCH"
        finally:
            path.write_bytes(original)
    test("pin_drift", "changed script blocked", drift)

    def blocked():
        ref = add("absent", str(root / "absent-runtime"), "dummy")
        result = cli("check", ref, reject=True)
        require(not result["ready"], "missing runtime accepted")
        return result["blockers"][0]["code"]
    test("absent", "runtime absent, preflight fails", blocked)

    def many():
        ref = add("batch", py, "unhappy.py", "audit", flags=("--json-output",))
        state = lab.receipt(cli("start", ref, "--count", "12", "--wait", "--key", "twelve"))
        require(state["round"] == 12 and (root / "writes.txt").read_text().count("one") == 12,
                "wrong batch size")
        return "12 writes, one start"
    test("batch", "one start for 12 rounds", many)

    def stop(now):
        if not now:
            add("tick", py, "unhappy.py", "pulse")
        state = cli("start", "tick@1", "--forever", "--delay-ms", "2000", "--brief")
        rid = state["runId"]
        try:
            require(any(i["runId"] == rid for i in cli("active", "--brief")), "active run missing")
            until = time.monotonic() + 5
            while not (root / "pulse.log").exists() and time.monotonic() < until:
                time.sleep(.04)
            cli("stop", rid, *(["--now"] if now else []))
            # Cancellation of a running process and stopping during a delay are distinct.
            until = time.monotonic() + 6
            while True:
                status = cli("status", rid)
                if status["phase"] == "ended":
                    break
                require(time.monotonic() < until, "stop timeout")
                time.sleep(.04)
            done = lab.receipt(status)
            allowed = ("stopped", "cancelled") if now else ("stopped",)
            require(done["outcome"] in allowed, "unexpected stop outcome")
            require(done["stopIntent"] == ("now" if now else "after_round"), "wrong stop mode")
            return done["stopIntent"]
        finally:
            if (root / "pulse.log").exists():
                (root / "pulse.log").unlink()
    test("stop_after", "stop after round", lambda: stop(False))
    test("stop_now", "immediate stop", lambda: stop(True))

    def restart():
        count = len(cli("history"))
        lab.close()
        require(not cli("doctor", "--no-start", reject=True)["ready"], "passive doctor started daemon")
        require(len(cli("history")) == count and cli("describe", target)["revision"] == "sales@1",
                "history or target lost")
        return "retained history and preset"
    test("restart", "reconnect without losing prior state", restart)


def faults(lab):
    py, root = sys.executable, lab.root
    schema = write(root / "schema.json", {"type": "object", "required": ["n"],
                                         "properties": {"n": {"type": "integer"}}})
    for mode, options, expected in (
        ("stall", ("--timeout-ms", "400"), "TIMEOUT"),
        ("noise", ("--json-output",), "JSON"),
        ("oversize", ("--json-output",), "TRUNCAT"),
        ("type", ("--json-output", "--output-schema", schema), "OUTPUT"),
        ("nonzero", (), "bad date at row 7"),
    ):
        def run():
            ref = lab.add(mode, py, "unhappy.py", mode, flags=options)
            diag = lab.error(ref)
            require(expected in str(diag), str(diag)[:450])
            return diag["code"]
        lab.measure(mode, f"fail with {expected}", run)

    def false_success():
        ref = lab.add("promise", py, "unhappy.py", "false_success")
        state = lab.run(ref)
        require(state["outcome"] == "succeeded" and not (root / "invoice.pdf").exists(), "fixture")
        return "process succeeded, required PDF missing"
    lab.measure("false_success", "business failure despite exit 0", false_success)



def operations(lab):
    from concurrent.futures import ThreadPoolExecutor
    root, cli, add, test = lab.root, lab.cli, lab.add, lab.measure
    py = sys.executable

    def dispatch(name, *flags):
        return add(name, py, "dispatch.py", name, flags=flags)

    def lines(name):
        path = root / f"{name}.log"
        return len(path.read_text().splitlines()) if path.exists() else 0

    def eventual(read, ready):
        end = time.monotonic() + 9
        while time.monotonic() < end:
            item = read()
            if ready(item):
                return item
            time.sleep(.12)
        raise TimeoutError("job did not reach expected state")

    def delivery():
        for name in ("packing", "labels", "reject", "ship"):
            dispatch(name)
        flow = {"name": "dispatch",
                "inputSchema": {"type": "object", "properties": {"invalid": {"type": "boolean"}}},
                "steps": [{"id": key, "uses": key, "parallel": "docs"} for key in ("packing", "labels")] +
                         [{"id": "reject", "uses": "reject", "when": {"from": "input.invalid", "equals": True}},
                          {"id": "ship", "uses": "ship"}],
                "output": {"from": "steps.ship.output.stdout"}}
        cli("publish", write(root / "flow.json", flow))
        state = lab.run("dispatch@1", "--input", write(root / "valid.json", {"invalid": False}))
        require([s["status"] for s in state["steps"]] == ["succeeded", "succeeded", "skipped", "succeeded"]
                and lines("sent") == 1, "incorrect barrier, branch or dispatch")
        return "two workers overlapped, one shipment"
    test("shipment", "parallel packing + labels, skip reject and ship once", delivery)

    def reject():
        diag = lab.error("dispatch@1", "--input", write(root / "invalid.json", {"invalid": True}))
        require(diag["step"] == "reject" and lines("sent") == 1, "dispatched invalid order")
        return "rejected, no new shipment"
    test("invalid_address", "fail at reject, do not ship", reject)

    def contention():
        target = dispatch("queue")
        def submit(_):
            return cli("run", target, "--key", "same-submit", "--brief")["runId"]
        with ThreadPoolExecutor(6) as pool:
            ids = list(pool.map(submit, range(6)))
        require(len(set(ids)) == 1 and lines("queue") == 1, "duplicate submission")
        return "6 simultaneous callers, 1 run"
    test("concurrent_submit", "one side effect per key", contention)

    def env():
        ref = dispatch("env", "--clean-env", "--env", "RO_SITE=branch3", "--json-output")
        actual = lab.run(ref)["detail"]["output"]
        require(actual == ["branch3", None], "unexpected inheritance")
        return actual
    test("clean_environment", "explicit variable kept, parent marker absent", env)

    def note():
        ref = dispatch("retry")
        diag = lab.error(ref)
        err = cli("retry", diag["runId"], "--note", "", reject=True)
        require("REVIEW_NOTE_REQUIRED" in str(err) and lines("retry") == 0, "unreviewed retry")
        return "empty review rejected"
    test("unreviewed", "no retry without a review note", note)

    def reviewed():
        rid = cli("history", "--target", "retry@1", "--limit", "1")[0]["runId"]
        require(lines("retry") == 0, "earlier write")
        (root / "approved").touch()
        args = ("retry", rid, "--note", "checked no writes; prerequisite now present", "--key", "approved")
        state = lab.receipt(cli(*args, "--wait"))
        require(state["retryOf"] == rid and cli(*args)["runId"] == state["runId"] and
                lines("retry") == 1, "retry lost lineage or duplicated effects")
        return "one linked retry"
    test("reviewed", "new linked run with one side effect", reviewed)

    def recipe():
        path = root / "job.recipe"
        cli("recipe", "ship@1", "--output", path)
        require(str(root) not in path.read_text(), "absolute path")
        dest = root / "other"
        dest.mkdir()
        shutil.copy2(root / "dispatch.py", dest)
        cli("install-recipe", path, "--cwd", dest, "--program", py, "--name", "branch")
        lab.run("branch@1")
        require((dest / "sent.log").read_text().strip() == "shipped" and lines("sent") == 1, "wrong cwd")
        return "independent destination, original log untouched"
    test("migrate", "recipe moved to a different directory", recipe)

    def corruption():
        data = json.loads((root / "job.recipe").read_bytes())
        data["recipe"]["task"]["name"] = "spoof"
        err = cli("install-recipe", write(root / "edited.recipe", data), "--cwd", root, reject=True)
        require("RECIPE_DIGEST_MISMATCH" in str(err), "tampered recipe accepted")
        return "RECIPE_DIGEST_MISMATCH"
    test("edited_recipe", "refuse edited recipe", corruption)

    def optimistic():
        err = cli("add", "ship", "--expected", "0", "--", py, "dispatch.py", "reject", reject=True)
        require("REVISION_CONFLICT" in str(err) and cli("describe", "ship")["target"] == "ship@1",
                "stale edit not blocked")
        return "stale registration refused"
    test("stale_editor", "keep competing registration intact", optimistic)

    def restore():
        cli("add", "ship", "--expected", "1", "--", py, "dispatch.py", "reject")
        require(cli("rollback", "ship@1")["revision"] == "ship@3", "lost lineage")
        lab.run("ship@3")
        require(lines("sent") == 2, "wrong command restored")
        return "ship@3 reproduced ship@1"
    test("rollback", "restore as new revision", restore)

    def shutdown():
        rid = cli("start", dispatch("delay"))["runId"]
        eventual(lambda: (root / "delay.ready").exists(), bool)
        err = cli("shutdown", reject=True)
        result = lab.receipt(cli("watch", rid))
        require("error" in err and result["outcome"] == "succeeded", "task lost")
        return "busy service refused shutdown"
    test("busy_shutdown", "do not abandon in-flight job", shutdown)

    def scheduled(name, *args):
        cli("schedule", name, "shipment_watch@1", *args)

    def lookup(name):
        return next(item for item in cli("schedules") if item["name"] == name)

    def triggered(name):
        rid = eventual(lambda: lookup(name), lambda i: i["lastRun"])["lastRun"]
        state = lab.receipt(cli("watch", rid))
        require(state["outcome"] == "succeeded", "scheduled work failed")
        return rid

    def watch():
        dispatch("shipment_watch")
        f = root / "orders.in"
        scheduled("observe", "--watch", f)
        try:
            f.write_text("new order")
            triggered("observe")
        finally:
            cli("unschedule", "observe")
        require(lines("shipment_watch") == 1, "unexpected number of file triggers")
        return "one observed creation"
    test("file_inbox", "create local input, run once", watch)

    def resume():
        scheduled("deadline", "--at", str(int(time.time()*1000) + 1200))
        lab.close()
        time.sleep(1.4)
        previous = lines("shipment_watch")
        require(not cli("--no-start", "doctor", reject=True)["ready"], "passive read woke service")
        try:
            triggered("deadline")
        finally:
            cli("unschedule", "deadline")
        require(lines("shipment_watch") == previous + 1, "missed deadline not recovered")
        return "one overdue execution after restart"
    test("overdue", "passive doctor stays offline, normal query resumes schedule", resume)

    def drift():
        path = root / "dispatch.py"
        original = path.read_bytes()
        scheduled("timed", "--every-ms", "900")
        try:
            triggered("timed")
            previous = lines("shipment_watch")
            path.write_bytes(original + b"\n# changed")
            info = eventual(lambda: lookup("timed"), lambda i: i["error"])
            require("COMMAND_CHANGED" in info["error"] and previous == lines("shipment_watch"),
                    "changed script executed")
        finally:
            cli("unschedule", "timed")
            path.write_bytes(original)
        return "paused before running changed code"
    test("timer_drift", "do not silently run changed scheduled code", drift)

    def scan():
        folder = root / "bulk"
        folder.mkdir()
        (folder / "中文.py").write_text("raise Exception('preview only')")
        (folder / "other.lua").write_text("print(10)")
        (folder / "notes.txt").touch()
        start = len(cli("history"))
        cmd = ("scan", folder, "--prefix", "preview", "--runtime", "lua=lua")
        before = cli("commands")
        # A fuzzy search for "preview" also matches the pre-existing clean_preview task.
        require(len(cli(*cmd)) == 2 and cli("commands") == before, "preview mutated database")
        require(len(cli(*cmd, "--apply")) == 2, "not registered")
        registered = cli("commands")
        require(len(registered) == len(before) + 2, "unexpected registration count")
        (folder / "third.py").touch()
        err = cli(*cmd, "--apply", reject=True)
        require("REVISION_CONFLICT" in str(err) and cli("commands") == registered and
                len(cli("history")) == start, "partial batch or unrequested execution")
        return "two registrations, atomic rollback on conflict"
    test("bulk_scan", "custom extension, no side effects or partial registration", scan)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bins", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    import tiktoken
    enc = tiktoken.get_encoding("o200k_base")
    args.out.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(prefix="runonce-jobs-") as tmp, args.out.open("x", encoding="utf8") as log:
        root = Path(tmp) / "办公 tasks"
        shutil.copytree(HERE / "fixtures", root)
        lab = Lab(args.bins.resolve(), root, log, enc)
        try:
            os.environ['RO_PARENT'] = 'ambient-marker'
            for suite in [office, lifecycle, faults, operations]:
                suite(lab)
        finally:
            lab.close()
    print(lab.ok, "checks passed,", lab.calls, "CLI calls. Failed checks:", lab.failures)
    return bool(lab.failures)


if __name__ == "__main__":
    sys.exit(main())
