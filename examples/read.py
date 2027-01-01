"""Python 3 + opt CLI: check the campus archive and recover its 39-byte rows."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def run(cli, *args):
    return json.loads(subprocess.check_output([cli, *map(str, args)]))


if __name__ == "__main__":
    exe = sys.argv[1] if len(sys.argv) > 1 else "opt"
    base = Path(__file__).resolve().parents[1]
    source = base / "samples" / "rtc360-campus.opt"
    oracle = json.loads(source.with_suffix(".json").read_text(encoding="utf-8"))
    if hashlib.sha256(source.read_bytes()).hexdigest() != oracle["fileSha256"]:
        raise ValueError("Sample bytes differ from release")
    proof = run(exe, "verify", source)
    for key in ("version", "pointCount", "logicalSha256"):
        if proof[key] != oracle[key]:
            raise ValueError("Mismatch: " + key)
    box = oracle["query"]["box"]
    result = run(exe, "query", source, *box)
    if result["matches"] != oracle["query"]["matches"]:
        raise ValueError("Unexpected selection")
    sample = result["examples"][0]["source"]
    if any(sample[k] != v for k, v in oracle["query"]["firstReturn"].items()):
        raise ValueError("First scanner address or range differs")
    with tempfile.TemporaryDirectory() as work:
        restored = Path(work) / "patch.ply"
        run(exe, "decode", source, restored)
        if hashlib.sha256(restored.read_bytes()).hexdigest() != proof["logicalSha256"]:
            raise ValueError("Decoded PLY bytes differ")
    print(json.dumps({"verified": proof["pointCount"], "inside": result["matches"],
                      "first": sample}, ensure_ascii=False, indent=2))
