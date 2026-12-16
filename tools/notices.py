"""Collect notices from the locked target's Cargo registry sources."""
from pathlib import Path
import subprocess
import json

ROOT = Path(__file__).resolve().parents[1]


def write_notices(dest, target, desktop):
    crates = {}
    for manifest in (["Cargo.toml", "desktop/Cargo.toml"] if desktop else ["Cargo.toml"]):
        meta = subprocess.check_output(["cargo", "metadata", "--locked", "--format-version=1",
                                        "--manifest-path", manifest, "--filter-platform", target], cwd=ROOT)
        for pkg in json.loads(meta)["packages"]:
            if pkg["source"]:
                crates[pkg["name"], pkg["version"]] = pkg

    # These workspace members ship without the upstream root notice.
    extra = {"uuid-simd": "simd", "vsimd": "simd", "taffy": "taffy",
             "seahash": "seahash"}
    sections = {}
    index = ["RunOnce third-party notices", "",
             "Includes build dependencies. Original sources and license files are available",
             "from the versioned crate links. Alternative licenses are shown as published.",
             "MPL-2.0 components are used unmodified. Their source is linked below.", ""]
    for (name, version), pkg in sorted(crates.items()):
        directory = Path(pkg["manifest_path"]).parent
        paths = sorted(p for p in directory.iterdir() if p.is_file() and
                       p.name.lower().startswith(("license", "licence", "notice", "copying", "copyright")))
        if name.startswith("rust-i18n-") and not paths:
            paths.append(directory.parent / ("rust-i18n-" + version) / "LICENSE")
        if name in extra:
            paths.append(ROOT / "tools/licenses" / (extra[name] + ".txt"))
        if not paths and "Apache-2.0" in (pkg["license"] or ""):
            paths.append(next(Path(p["manifest_path"]).parent / "LICENSE-APACHE"
                              for p in crates.values() if p["name"] == "serde"))
        refs = []
        for path in paths:
            content = path.read_text(encoding="utf-8", errors="replace").strip()
            if content:
                refs.append(str(sections.setdefault(content, len(sections) + 1)))
        index.append(f'{name} {version} | {pkg["license"] or "see notice"} | '
                     f'https://crates.io/crates/{name}/{version} | {", ".join(refs)}')
    for body, number in sections.items():
        index.extend(("", f"---- Notice {number} ----", body))
    (dest / "THIRD-PARTY-NOTICES.txt").write_text("\n".join(index) + "\n", encoding="utf8")
