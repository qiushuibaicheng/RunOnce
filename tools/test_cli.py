"""CLI-first acceptance in a fresh home without MCP, a desktop or an installed skill."""
import concurrent.futures
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from package import FLAGS, SUFFIX


def test(bins):
    with tempfile.TemporaryDirectory(prefix="runonce-cli-") as tmp:
        cwd = Path(tmp)
        home = cwd / "测试 data"
        for name in ("smp", "smpd"):
            shutil.copy2(bins / (name + SUFFIX), cwd)
        exe = cwd / ("smp" + SUFFIX)
        env = dict(os.environ, SMP_HOME=str(home), SMP_NO_START="false")

        def cli(*args, failed=False):
            p = subprocess.run([exe, "--json", *args], cwd=cwd, env=env, timeout=20,
                               capture_output=True, creationflags=FLAGS)
            assert (p.returncode != 0) == failed, (args, p.stdout[:500], p.stderr[:200])
            return json.loads(p.stdout)

        def close():
            if (home / "endpoint.json").exists():
                cli("shutdown")
                for _ in range(100):
                    if not (home / "endpoint.json").exists():
                        time.sleep(.15)
                        return
                    time.sleep(.05)
                raise RuntimeError("Service did not exit")

        assert not cli("doctor", "--no-start", failed=True)["ready"]
        (cwd / "preview.py").write_text("raise RuntimeError('never run')")
        assert any(i["name"] == "local.preview.py" for i in cli("scan", "."))
        assert cli("run", "tick", "--forever", failed=True)["code"] == "INVALID_ARGUMENTS"
        cli("shutdown", failed=True)
        assert not cli("skill", "status", failed=True)["ready"]
        assert "name: runonce" in cli("skill", "show")["content"]
        assert "smp add" in cli("skill", "show", "author")["content"]
        assert "history" in cli("skill", "show", "mcp")["content"]
        assert not (cwd / ".agents").exists()
        assert cli("skill", "install")["created"]
        assert cli("skill", "status")["ready"]
        dest = cwd / "临时 skills"
        info = cli("skill", "install", "--dir", dest)
        assert not cli("skill", "install", "--dir", dest)["created"]
        path = Path(info["path"]) / "SKILL.md"
        path.write_text("custom")
        assert cli("skill", "status", "--dir", dest, failed=True)["different"] == ["SKILL.md"]
        cli("skill", "install", "--dir", dest, failed=True)
        assert path.read_text() == "custom" and not home.exists()
        home.mkdir()
        (home / "endpoint.json").write_text('{"port":1,"token":"stale-for-test"}')
        try:
            with concurrent.futures.ThreadPoolExecutor(6) as pool:
                checks = list(pool.map(lambda _: cli("doctor"), range(6)))
            assert all(d["ready"] and d["cli"] == d["service"] for d in checks)
            assert all("token" not in json.dumps(d) for d in checks)
            assert cli("doctor", "--no-start")["ready"]
            (cwd / "test.py").write_text("with open('count','a') as f: f.write('x')\n")
            cli("add", "tick", "--expected", "0", "--", sys.executable, "test.py")
            cli("save", "loop", "tick@1", "--forever", "--delay-ms", "60000")
            target = "preset:loop@1"
            assert cli("describe", target)["revision"] == "tick@1"
            assert cli("check", target, "--count", "1")["ready"]
            args = ("run", target, "--key", "one-intent", "--brief")
            run = cli(*args)
            assert run["outcome"] == "succeeded" and run["round"] == 1
            assert cli(*args)["runId"] == run["runId"]
            assert (cwd / "count").read_text() == "x"
            cli("add", "fail", "--", sys.executable, "-c", "raise SystemExit(23)")
            failed = cli("run", "fail@1", "--brief", failed=True)
            assert failed["outcome"] == "failed" and failed["runId"] in failed["diagnose"]
            diag = cli("diagnose", failed["runId"], "--brief")
            assert diag["needsReview"] and diag["processes"][0]["exit"] == 23
            assert diag["code"] == "PROCESS_EXIT"
            close()
            assert len(cli("history")) == 2
            assert cli("history", "--limit", "1")[0]["runId"] == failed["runId"]
            assert cli("history", "--target", target, "--brief")[0]["runId"] == run["runId"]
            assert cli("history", "--target", "fail@2") == []
        finally:
            close()
    print("CLI-first acceptance passed")


if __name__ == "__main__":
    test(Path(sys.argv[1]).resolve())
