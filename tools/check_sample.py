"""Check byte length, file identity, and the footer of an OPT 1.3 release."""
from pathlib import Path
import json
import sys
import hashlib
import struct

def check(path, reference):
    expected = json.loads(reference.read_text(encoding="utf8"))
    h = hashlib.sha256()
    if path.stat().st_size != expected["bytes"]:
        raise ValueError("Length mismatch")
    with path.open("rb") as f:
        for b in iter(lambda: f.read(8 << 20), b""):
            h.update(b)
        if h.hexdigest() != expected["fileSha256"]:
            raise ValueError("File hash mismatch")
        f.seek(-16, 2)
        n, end = struct.unpack("<Q8s", f.read(16))
        f.seek(0)
        if end != f.read(8) or end != b"OPTC\x01\x03\r\n" or not 0 < n <= min(128 << 20, path.stat().st_size-56):
            raise ValueError("Invalid OPT 1.3 footer")
        f.seek(-48-n, 2)
        blob = f.read(n)
        if hashlib.sha256(blob).digest() != f.read(32):
            raise ValueError("Index digest mismatch")
        meta = json.loads(blob)
    if meta["sha256"] != expected["logicalSha256"] or sum(s["n"] for s in meta["stripes"]) != expected["pointCount"]:
        raise ValueError("Unexpected logical stream")
    for i, s in enumerate(meta["rays"], 1):
        if (s["job"] != expected["location"] or s["id"] != i or
                s["uid"] not in (f"campus-{i:02d}", "public-patch-01")):
            raise ValueError("Unexpected station metadata")
    print(path.name, expected["location"], expected["pointCount"], h.hexdigest())

if __name__ == "__main__":
    check(Path(sys.argv[1]), Path(sys.argv[2]))
