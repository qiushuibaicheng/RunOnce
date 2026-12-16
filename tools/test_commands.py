"""End-to-end acceptance for native processes. Uses isolated homes and real executables."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import venv
from pathlib import Path

from package import FLAGS, SUFFIX, service


def wait_for(read, predicate, timeout=20):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        value = read()
        if predicate(value):
            return value
        time.sleep(.1)
    raise AssertionError(value)


def run(bins):
    with tempfile.TemporaryDirectory(prefix="runonce-test-") as tmp:
        root = Path(tmp)
        files = root / "中文 task"
        files.mkdir()
        python = sys.executable
        data = root / "home"

        def denied(*args):
            p = subprocess.run([bins / ("smp" + SUFFIX), "--home", data, "--json", *args],
                               cwd=root, creationflags=FLAGS, capture_output=True, timeout=30)
            assert p.returncode != 0, args
            return json.loads(p.stdout)

        def write(name, content):
            path = files / name
            path.write_text(content, encoding="utf8")
            return path

        def put(name, obj):
            return write(name, json.dumps(obj))

        def eventual(cli, rid, phase="ended"):
            return wait_for(lambda: cli("status", rid), lambda s: s["phase"] == phase)

        write("config.txt", "relative")
        entry = write("hello.py", """from pathlib import Path
import sys, os, json
with open("counter","a") as f: f.write("x")
print(json.dumps([sys.argv[1:], Path("config.txt").read_text(), os.getenv("MODE")]))
""")
        original = {f.name: f.read_bytes() for f in files.iterdir()}
        args = ["--cwd", files, "--env", "MODE=work", "--json-output", "--", python, "hello.py", "{{input}}", "--json"]
        payload = put("input.json", {"input": "hello 中文 && $test | > %1"})
        with service(bins, data) as cli:
            assert cli("add", "hello", "--description", "打印参数", *args)["revision"] == "hello@1"
            assert cli("check", "hello", "--input", payload)["ready"]
            assert not denied("check", "hello")["ready"]
            assert len(cli("scan", files)) == 1
            assert cli("scan", files, "--apply")[0]["revision"] == "local.hello.py@1"
            assert "REVISION_CONFLICT" in denied("scan", files, "--apply")["error"]
            assert {f.name: f.read_bytes() for f in files.iterdir() if f != payload} == original
            result = cli("start", "hello", "--wait", "--input", payload)
            assert result["detail"]["output"] == [[json.loads(payload.read_bytes())["input"], "--json"], "relative", "work"]
            assert (files / "counter").read_text() == "x"
            cli("remove", "hello")
            assert not denied("check", "hello@1", "--input", payload)["ready"]
            assert cli("status", result["runId"])["outcome"] == "succeeded" and entry.is_file()
            cli("restore", "hello")
            cli("add", "hello", "--", python, "--version")
            assert cli("rollback", "hello@1")["revision"] == "hello@3"
            assert cli("start", "hello", "--input", payload, "--wait")["detail"] == result["detail"]
            cli("add", "absent", "--", "nonexistent-runonce-program", "missing.py")
            assert denied("check", "absent")["blockers"][0]["code"] == "PROGRAM_MISSING"
            bad = write("exit.py", "import sys;print('x'*80000);print('oops',file=sys.stderr);sys.exit(7)")
            cli("add", "bad", "--", python, bad)
            rid = denied("start", "bad", "--wait")["runId"]
            d = cli("diagnose", rid)
            p = d["processes"][0]
            assert d["needsReview"] and p["exit"] == 7 and p["stdout"]["truncated"] and "oops" in p["stderr"]["text"]
            assert "REVIEW_NOTE_REQUIRED" in denied("retry", rid, "--note", "")["error"]
            write("exit.py", "print('recovered')")
            retry = cli("--key", "reviewed-1", "retry", rid, "--note", "verified no writes", "--wait")
            assert retry["retryOf"] == rid and retry["outcome"] == "succeeded"
            assert cli("--key", "reviewed-1", "retry", rid, "--note", "verified no writes")["runId"] == retry["runId"]
            write("exit.py", "import sys; sys.exit(7)")
            delay = write("sleep.py", "import time;time.sleep(60)")
            cli("add", "slow", "--timeout-ms", "400", "--", python, delay)
            assert "TIMEOUT" in denied("start", "slow", "--wait")["detail"]["error"]
            cli("add", "long", "--", python, delay)
            rid = cli("start", "long")["runId"]
            eventual(cli, rid, "running")
            cli("stop", rid, "--now")
            assert eventual(cli, rid)["outcome"] == "cancelled"
            echo = write("echo.py", "print('old')")
            cli("add", "locked", "--pin", "--", python, echo)
            cli("add", "live", "--", python, echo)
            rid = cli("start", "live", "--forever", "--delay-ms", "1200")["runId"]
            eventual(cli, rid, "waiting")
            write("echo.py", "print('new')")
            assert "COMMAND_CHANGED" in eventual(cli, rid)["detail"]["error"]
            assert denied("check", "locked")["blockers"][0]["code"] == "PIN_MISMATCH"
            assert cli("start", "live", "--wait")["detail"]["output"]["stdout"].strip() == "new"
            rid = cli("start", "live", "--forever", "--delay-ms", "10000")["runId"]
            eventual(cli, rid, "waiting")
            assert cli("stop", rid)["outcome"] == "stopped"
            if shutil.which("node"):
                js = write("run.js", "console.log('js')")
                cli("add", "nodejs", "--", js)
                assert cli("start", "nodejs", "--wait")["detail"]["output"]["stdout"].strip() == "js"
            ext = write("demo.custom", "print('extension')")
            custom = cli("scan", files, "--prefix", "custom", "--runtime", "custom=" + python)
            assert any(i["description"] == ext.name for i in custom)
            cli("add", "portable", "--cwd", files, "--alias", "我的工具", "--", python, "demo.custom")
            assert cli("search", "我的工具")[0]["target"] == "portable@1"
            recipe = root / "task.recipe.json"
            cli("recipe", "portable", "-o", recipe)
            assert str(root) not in str(json.loads(recipe.read_bytes()))
            dest = root / "other"
            dest.mkdir()
            shutil.copy2(ext, dest)
            cli("install-recipe", recipe, "--name", "migrated", "--cwd", dest, "--program", python)
            assert cli("start", "migrated", "--wait")["detail"]["output"]["stdout"].strip() == "extension"
            copy = json.loads(recipe.read_bytes())
            copy["recipe"]["task"]["name"] = "tampered"
            assert "RECIPE_DIGEST_MISMATCH" in denied("install-recipe", put("edit.json",copy), "--cwd", dest)["error"]
            # A referenced project can keep its own interpreter. Cancellation must
            # stop the grandchild too, even when no SDK is present.
            venv.EnvBuilder(with_pip=False).create(files / ".venv")
            write("probe.py", "import sys,os;print(os.path.samefile('.venv',sys.prefix))")
            cli("add", "virtual", "--cwd", files, "--", "probe.py")
            assert cli("start", "virtual", "--wait")["detail"]["output"]["stdout"].strip() == "True"
            if shutil.which("pwsh"):
                write("probe.ps1", "Write-Output 'powershell-ok'")
                cli("add", "powershell", "--cwd", files, "--", "probe.ps1")
                assert cli("start", "powershell", "--wait")["detail"]["output"]["stdout"].strip() == "powershell-ok"
            write("child.py", """import time
from pathlib import Path
Path('ready').touch()
time.sleep(2)
Path('leaked').touch()
""")
            write("parent.py", """import subprocess,sys,time
subprocess.Popen([sys.executable,'child.py'])
time.sleep(60)
""")
            cli("add", "parent", "--cwd", files, "--", "parent.py")
            rid = cli("start", "parent")["runId"]
            wait_for(lambda: (files / "ready").exists(), bool)
            cli("stop", rid, "--now")
            assert eventual(cli, rid)["outcome"] == "cancelled"
            time.sleep(2.1)
            assert not (files / "leaked").exists()
            print("Commands, registration, revision history, cancellation and drift checks passed", flush=True)

            # Two steps must overlap: each requires the other's marker.
            write("overlap.py", """import sys, time
from pathlib import Path
Path(sys.argv[1]).touch()
for i in range(100):
    if Path(sys.argv[2]).exists(): break
    time.sleep(.05)
else: raise RuntimeError("steps did not overlap")
print("finished")
""")
            for name, other in (("left", "right"), ("right", "left")):
                cli("add", name, "--cwd", files, "--", python, "overlap.py", name, other)
            flow = {"name": "group", "inputSchema": {"type": "object", "properties": {"fail": {"type": "boolean"}}},
                    "steps": [{"id": key, "uses": key, "parallel": "both"} for key in ("left", "right")] +
                             [{"id": "optional", "uses": "bad", "when": {"from": "input.fail", "equals": True}},
                              {"id": "last", "uses": "live"}],
                    "output": {"from": "steps.left.output.stdout"}}
            cli("publish", put("flow.json", flow))
            state = cli("start", "group", "--input", put("ok.json", {"fail": False}), "--wait")
            assert [s["status"] for s in state["steps"]] == ["succeeded", "succeeded", "skipped", "succeeded"]
            assert state["detail"]["output"].strip() == "finished"
            failure = denied("start", "group", "--input", put("fail.json", {"fail": True}), "--wait")
            assert failure["step"] == "optional" and failure["steps"][-1]["status"] == "skipped"
            print("Parallel barrier and conditional flow verified", flush=True)
            watch = files / "observed"
            cli("schedule", "changes", "live", "--watch", watch)
            cli("schedule", "once", "live", "--at", str(int(time.time()*1000)+1800))
            cli("shutdown")
            time.sleep(.5)
        with service(bins, data) as cli:
            def lookup(name):
                return next(x for x in cli("schedules") if x["name"] == name)
            watch.write_text("updated")
            for name in ("changes", "once"):
                trigger = wait_for(lambda: lookup(name), lambda t: t["lastRun"])
                assert eventual(cli, trigger["lastRun"])["outcome"] == "succeeded"
                cli("unschedule", name)
            cli("schedule", "repeated", "live", "--every-ms", "600")
            first = wait_for(lambda: lookup("repeated"), lambda t: t["lastRun"])
            again = wait_for(lambda: lookup("repeated"), lambda t: t["lastRun"] != first["lastRun"])
            assert eventual(cli, again["lastRun"])["outcome"] == "succeeded"
            write("echo.py", "print('changed again')")
            item = wait_for(lambda: lookup("repeated"), lambda t: t["error"])
            assert "COMMAND_CHANGED" in item["error"]
            cli("unschedule", "repeated")
            assert not cli("schedules")
            print("Durable scheduling, watched file, interval and drift pause verified", flush=True)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
