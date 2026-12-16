"""Install, check and uninstall the MSI on a clean Windows test account."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import winreg

from package import sha256, smoke
from test_mcp import test
from windows import verify


def main(msi):
    if not __debug__:
        raise RuntimeError("Enable Python assertions")
    assert sha256(msi) == Path(str(msi) + ".sha256").read_text().split()[0]
    bins = Path(os.environ["LOCALAPPDATA"]) / "Programs/RunOnce"
    link = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs/RunOnce.lnk"
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\RunOnce\Installer"):
            raise RuntimeError("RunOnce already installed")
    except FileNotFoundError:
        pass
    if bins.exists() or link.exists():
        raise RuntimeError("Existing installation or shortcut, use a clean test account")
    with tempfile.TemporaryDirectory(prefix="runonce-install-") as work:
        data = Path(work) / "data"

        def run(action):
            subprocess.run(["msiexec.exe", action, msi, "/qn", "/norestart"],
                           check=True, timeout=180)

        run("/i")
        try:
            assert link.is_file()
            verify(bins, msi)
            smoke(bins, data)
            test(bins)
            from test_commands import run as test_commands
            test_commands(bins)
        finally:
            run("/x")
        assert not link.exists() and not bins.exists()
        assert (data / "smp.sqlite3").is_file()
        print("Verified per-user install, Start shortcut, CLI, MCP, uninstall and test data retention")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
