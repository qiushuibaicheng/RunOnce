"""Build a per-user Windows x64 MSI from tools/package.py output."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import uuid
import xml.etree.ElementTree as ET

from package import ROOT, check_paths, sha256, smoke

WIX_SHA = "f30ef0c74e2a986126539c5780be93ac24e8136eaf723b1937b26272703ae173"
UPGRADE = uuid.UUID("3767d021-f02a-4952-9152-539f7704fbb9")
DIST = ROOT / "dist"


def wix():
    cache = ROOT / "target"
    package = cache / "wix.zip"
    cache.mkdir(exist_ok=True)
    if not package.exists():
        urllib.request.urlretrieve(
            "https://api.nuget.org/v3-flatcontainer/wix/5.0.2/wix.5.0.2.nupkg", package)
    if sha256(package) != WIX_SHA:
        raise RuntimeError("WiX archive checksum mismatch")
    folder = cache / "wix-5.0.2"
    shutil.unpack_archive(package, folder, "zip")
    return folder / "tools/net6.0/any/wix.dll"


def author(source, version, path):
    add = ET.SubElement
    doc = ET.Element("Wix", xmlns="http://wixtoolset.org/schemas/v4/wxs")
    pkg = add(doc, "Package", Name="RunOnce", Language="1033", Codepage="65001",
              Manufacturer="RunOnce contributors", Version=version, Scope="perUser",
              UpgradeCode=str(UPGRADE), InstallerVersion="500")
    add(pkg, "MajorUpgrade", DowngradeErrorMessage="A newer version of RunOnce is installed.")
    add(pkg, "MediaTemplate", EmbedCab="yes")
    programs = add(pkg, "StandardDirectory", Id="LocalAppDataFolder")
    folder = add(programs, "Directory", Id="ProgramsFolder", Name="Programs")
    root = add(folder, "Directory", Id="INSTALLFOLDER", Name="RunOnce")
    add(pkg, "StandardDirectory", Id="ProgramMenuFolder")
    feature = add(pkg, "Feature", Id="Main", Title="RunOnce")
    dirs = {source: root}
    for item in sorted(source.rglob("*")):
        parent = dirs[item.parent]
        rel = item.relative_to(source).as_posix()
        guid = uuid.uuid5(UPGRADE, rel)
        key = "R" + guid.hex
        if item.is_dir():
            dirs[item] = add(parent, "Directory", Id=key, Name=item.name)
            continue
        component = add(parent, "Component", Id=key, Guid=str(guid))
        add(feature, "ComponentRef", Id=key)
        add(component, "RegistryValue", Root="HKCU", Key=r"Software\RunOnce\Installer",
            Name=key, Type="integer", Value="1", KeyPath="yes")
        add(component, "File", Id="F" + key, Source=str(item))
        if rel == "RunOnce-Desktop.exe":
            add(component, "Shortcut", Id="StartRunOnce", Name="RunOnce", Directory="ProgramMenuFolder",
                Target="[INSTALLFOLDER]RunOnce-Desktop.exe", WorkingDirectory="INSTALLFOLDER")
        if item == next(p for p in sorted(item.parent.iterdir()) if p.is_file()):
            add(component, "RemoveFolder", Id="Remove" + key, On="uninstall")
    ET.ElementTree(doc).write(path, encoding="utf-8", xml_declaration=True)


def verify(path, msi):
    for line in (path / "SHA256SUMS").read_text(encoding="utf8").splitlines():
        digest, name = line.split("  ", 1)
        assert sha256(path / name) == digest, name
    check_paths(path, path)
    for prefix in (str(Path.home()), str(ROOT)):
        for encoding in ("utf-8", "utf-16le"):
            assert prefix.encode(encoding) not in msi.read_bytes()


def main():
    if sys.platform != "win32" or not __debug__:
        raise RuntimeError("Use Windows x64 and enable Python assertions")
    meta = json.loads(subprocess.check_output(["cargo", "metadata", "--no-deps", "--format-version=1"], cwd=ROOT))
    version = next(p["version"] for p in meta["packages"] if p["name"] == "smp")
    archive = DIST / f"RunOnce-{version}-x86_64-pc-windows-msvc.zip"
    assert sha256(archive) == Path(str(archive) + ".sha256").read_text().split()[0]
    with tempfile.TemporaryDirectory(prefix="runonce-msi-") as tmp:
        work = Path(tmp)
        shutil.unpack_archive(archive, work)
        source = work / "RunOnce"
        path = work / "installer.wxs"
        author(source, version, path)
        msi = work / f"RunOnce-{version}-windows-x64.msi"
        subprocess.run(["dotnet", wix(), "build", "-arch", "x64", "-o", msi, path],
                       cwd=work, check=True)
        extracted = work / "unpack"
        subprocess.run(["msiexec.exe", "/a", msi, "/qn", "/norestart", f"TARGETDIR={extracted}"],
                       cwd=work, check=True, timeout=120)
        bins = next(extracted.rglob("smp.exe")).parent
        verify(bins, msi)
        smoke(bins, work / "data")
        from test_mcp import test
        test(bins)
        result = DIST / msi.name
        shutil.copy2(msi, result)
        checksum = sha256(result)
        Path(str(result) + ".sha256").write_text(f"{checksum}  {msi.name}\n", encoding="ascii")
        print(result, checksum)


if __name__ == "__main__":
    main()
