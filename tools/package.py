"""Build and smoke-test a native, portable RunOnce release. Requires Python 3.10+."""
import argparse
import base64
from notices import write_notices
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
SUFFIX = ".exe" if sys.platform == "win32" else ""
FLAGS = getattr(subprocess, "CREATE_NO_WINDOW", 0)


def run(*args, cwd=ROOT, env=None):
    return subprocess.run(args, cwd=cwd, env=env, check=True, creationflags=FLAGS)


def sha256(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


@contextmanager
def service(bins, data, no_tools=False):
    env = dict(os.environ, SMP_HOME=str(data), SMP_ACTOR="package")
    if no_tools:
        env["PATH"] = str(bins)
    server = subprocess.Popen([bins / ("smpd" + SUFFIX)], env=env, cwd=data.parent,
                              creationflags=FLAGS)

    def cli(*args):
        result = subprocess.run([bins / ("smp" + SUFFIX), "--json", *args],
                                env=env, cwd=data.parent, capture_output=True,
                                creationflags=FLAGS, timeout=600)
        if result.returncode:
            raise RuntimeError((result.stdout + result.stderr).decode(errors="replace")[:2048])
        return json.loads(result.stdout)

    try:
        for _ in range(200):
            if (data / "endpoint.json").exists():
                break
            if server.poll() is not None:
                raise RuntimeError(f"smpd exited {server.returncode}")
            time.sleep(0.05)
        cli("capabilities")
        yield cli
    finally:
        if server.poll() is None:
            server.terminate()
        server.wait(timeout=10)


def sample(bins, work):
    with service(bins, work / "build-data") as cli:
        cli("init", "sample", "--name", "example.archive")
        cli("publish", "sample")
        flow = json.loads((ROOT / "templates/archive-flow.json").read_bytes())
        flow["name"] = "example.daily"
        for step in flow["steps"]:
            step["uses"] = "example.archive"
        flow["steps"][1]["input"]["directory"]["value"]["root"] = "example.backup"
        (work / "flow.json").write_text(json.dumps(flow), encoding="utf8")
        cli("publish", "flow.json")
        for name in ("inbox", "archive", "backup"):
            cli("bind", "example." + name, ".")
        inputs = {"source": {"root": "example.inbox", "relative": "daily.csv"},
                  "directory": {"root": "example.archive", "relative": ""}}
        (work / "input.json").write_text(json.dumps(inputs), encoding="utf8")
        cli("save", "daily-report", "example.daily", "--input", "input.json")
        cli("export", "preset:daily-report", "-o", bins / "example.smp")


def smoke(bins, data):
    with service(bins, data, no_tools=True) as cli:
        assert cli("example")["target"] == "preset:daily-report@1"
        assert not cli("history")
        ref = "preset:daily-report"
        assert cli("check", ref)["ready"]
        first = cli("start", ref, "--wait")
        assert first["outcome"] == "succeeded"
        folder = data / "example"
        digest = sha256(folder / "inbox/daily.csv")
        for rel in ("archive", "backup"):
            assert sha256(folder / rel / digest) == digest
        loop = cli("start", ref, "--forever", "--delay-ms", "30000")["runId"]
        for _ in range(200):
            if cli("status", loop)["phase"] == "waiting":
                break
            time.sleep(0.05)
        stopped = cli("stop", loop)
        assert stopped["outcome"] == "stopped" and stopped["round"] == 1
        assert stopped["detail"]["output"]["created"] is False
        assert cli("diagnose", loop)["outcome"] == "stopped"
        assert not cli("active")
        print("Verified extracted archive without Cargo on PATH", flush=True)


def check_paths(root, bins):
    private = {str(path) for path in (Path.home(), ROOT)}
    needles = {s.encode(enc) for p in private for s in (p, p.replace("\\", "/"), p.replace("\\", "\\\\"))
               for enc in ("utf-8", "utf-16le")}

    def check(name, content):
        if any(needle in content for needle in needles):
            raise RuntimeError(f"Local build path in {name}")

    for path in root.rglob("*"):
        if path.is_file():
            check(path.name, path.read_bytes())
    for script in json.loads((bins / "example.smp").read_bytes())["data"]["scripts"]:
        check("embedded sample", base64.b64decode(script["binary"], validate=True))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    variant = parser.add_mutually_exclusive_group()
    variant.add_argument("--headless", action="store_true", help="CLI, service, sample and MCP")
    variant.add_argument("--cli-only", action="store_true", help="CLI, service, Skill and sample without desktop or MCP")
    args = parser.parse_args()
    headless = args.headless or args.cli_only
    if not __debug__:
        raise RuntimeError("Do not disable smoke-test assertions")
    os.environ["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([
        f"--remap-path-prefix={Path.home()}=/user",
        f"--remap-path-prefix={ROOT}=/src",
    ])
    targets = ["--bin", "smp", "--bin", "smpd"] if args.cli_only else ["--bins"]
    run("cargo", "build", "--release", "--locked", "-p", "smp", *targets)
    if not headless:
        run("cargo", "build", "--locked", "--release", "--manifest-path", "desktop/Cargo.toml")
    dist = ROOT / "dist"
    dist.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="smp-build-") as tmp:
        work = Path(tmp)
        root = work / "RunOnce"
        mac = sys.platform == "darwin" and not headless
        subdir = Path("RunOnce.app/Contents/MacOS") if mac else Path(".")
        bins = root / subdir
        bins.mkdir(parents=True)
        programs = ["smp", "smpd"]
        if not args.cli_only:
            programs.append("runonce-mcp")
        for name in programs:
            shutil.copy2(ROOT / "target/release" / (name + SUFFIX), bins)
        if not headless:
            shutil.copy2(ROOT / "desktop/target/release" / ("smp-desktop" + SUFFIX),
                         bins / ("RunOnce-Desktop" + SUFFIX))
        if mac:
            info = dict(CFBundleExecutable="RunOnce-Desktop", CFBundleName="RunOnce",
                        CFBundleIdentifier="local.smp.desktop", CFBundlePackageType="APPL",
                        NSHighResolutionCapable=True)
            (bins.parent / "Info.plist").write_bytes(plistlib.dumps(info))
        with service(bins, work / "version") as cli:
            about = cli("capabilities")
        sample(bins, work)
        write_notices(root, about["hostTarget"], not headless)
        shutil.copytree(ROOT / "skills/runonce", root / "skills/runonce")
        for name in ["README.md", "README.zh-CN.md", "使用说明.md", "templates/archive-flow.json",
                     "LICENSE", "CONTRIBUTING.md", "SECURITY.md", "CHANGELOG.md"]:
            source = ROOT / name
            shutil.copy2(source, root)
        check_paths(root, bins)
        lines = [f"{sha256(p)}  {p.relative_to(root).as_posix()}\n"
                 for p in sorted(root.rglob("*")) if p.is_file()]
        (root / "SHA256SUMS").write_text("".join(lines), encoding="utf8")
        name = f'RunOnce-{about["version"]}-{about["hostTarget"]}'
        if args.cli_only:
            name += "-cli"
        elif args.headless:
            name += "-headless"
        fmt = "zip" if sys.platform == "win32" else "gztar"
        archive = Path(shutil.make_archive(str(work / name), fmt, work, root.name))
        test = work / "验收 install"
        shutil.unpack_archive(archive, test)
        extracted = test / "RunOnce"
        for line in lines:
            expected, relative = line.rstrip().split("  ", 1)
            assert sha256(extracted / relative) == expected
        smoke(extracted / subdir, test / "fresh")
        if args.cli_only:
            assert {p.name for p in extracted.glob("*" + SUFFIX) if p.is_file()
                    and (SUFFIX or os.access(p, os.X_OK))} == {p + SUFFIX for p in programs}
            # Keep the failing assertion and traceback in the CI log on Windows.
            from test_cli import test as test_cli
            test_cli(extracted)
        result = dist / archive.name
        checksum = sha256(archive)
        shutil.copy2(archive, result)
        (dist / (archive.name + ".sha256")).write_text(
            f"{checksum}  {archive.name}\n", encoding="utf8")
        print(result, checksum)


if __name__ == "__main__":
    main()
