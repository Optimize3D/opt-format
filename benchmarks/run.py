"""Run from the repository root. Python 3.9+, no third-party imports."""
import argparse
import hashlib
import json
import platform
import statistics
import subprocess
import tempfile
import time
from pathlib import Path


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(4 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run(binary, *args):
    return json.loads(subprocess.check_output([binary, *map(str, args)]))


def measure(cli, src, runs):
    reference = run(cli, "verify", src)
    result = {"pointCount": reference["pointCount"], "inputSha256": sha(src),
              "logicalSha256": reference["logicalSha256"],
              "machine": platform.machine(), "os": platform.system(), "trials": []}
    if reference["version"] != "1.3":
        raise ValueError("Supply a registered 1.3 archive")
    for trial in range(runs):
        with tempfile.TemporaryDirectory() as workspace:
            base = Path(workspace)
            ply, generic = base / "logical.ply", base / "generic.opt"
            run(cli, "decode", src, ply)
            receipt = run(cli, "encode", ply, generic)
            if sha(ply) != reference["logicalSha256"] or receipt["version"] != "1.2":
                raise ValueError("Baseline failed")
            sources = [("1.2", generic), ("1.3", src)]
            for profile, path in (sources if trial % 2 == 0 else reversed(sources)):
                row = {"run": trial + 1, "format": profile, "bytes": path.stat().st_size,
                       "plyBytes": ply.stat().st_size}
                for cmd in ("info", "verify", "decode"):
                    output = base / (profile + ".ply")
                    start = time.perf_counter_ns()
                    d = run(cli, cmd, path, *([output] if cmd == "decode" else []))
                    row[cmd + "Ms"] = (time.perf_counter_ns() - start) / 1e6
                    if cmd == "verify" and d["logicalSha256"] != reference["logicalSha256"]:
                        raise ValueError("Logical point stream differs")
                    if cmd == "decode" and sha(output) != reference["logicalSha256"]:
                        raise ValueError("PLY mismatch")
                result["trials"].append(row)
    result["medians"] = {}
    for version in ("1.2", "1.3"):
        rows = [r for r in result["trials"] if r["format"] == version]
        result["medians"][version] = {
            k: statistics.median(r[k] for r in rows)
            for k in ("bytes", "plyBytes", "infoMs", "verifyMs", "decodeMs")
        }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli")
    parser.add_argument("archive", type=Path, nargs="?", default=Path("samples/rtc360-campus.opt"))
    parser.add_argument("--runs", type=int, default=6)
    opt = parser.parse_args()
    if opt.runs < 1:
        parser.error("Set a positive repetition count")
    print(json.dumps(measure(opt.cli, opt.archive, opt.runs), indent=2))
