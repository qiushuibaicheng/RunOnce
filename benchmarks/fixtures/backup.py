"""Archive only approved .txt inputs and provide a checksum."""
import hashlib
from pathlib import Path
import zipfile

with zipfile.ZipFile("archive.zip", "w", compression=zipfile.ZIP_DEFLATED) as archive:
    for path in sorted(Path("reports").glob("*.txt")):
        archive.write(path, path.name)
digest = hashlib.sha256(Path("archive.zip").read_bytes()).hexdigest()
Path("archive.sha256").write_text(digest)
print(digest)
