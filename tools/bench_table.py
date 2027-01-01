"""Generate a deterministic, path-free comparison table from the published inputs."""
from pathlib import Path
import json
from statistics import median
import csv

folder = Path('benchmarks')
logs = json.loads((folder / 'device.json').read_text())
scale = json.loads((folder / 'scale.json').read_text())
sample = json.loads((folder / 'public.json').read_text())
campus = json.loads(Path('samples/campus-surface.json').read_text())
patch = json.loads(Path('samples/rtc360-campus.json').read_text())
assert scale['logicalRows'] == scale['instances'] * campus['pointCount'] > 15_000_000_000
assert scale["leaves"] == scale["instances"] * campus["lod"]["blocks"]
assert scale["highestReadId"] > 2**32
assert sample["inputSha256"] == patch["fileSha256"]
assert abs(median(scale['planTimesMs'])-scale["medianPlanMs"])<1e-9
assert len(scale['planTimesMs'])==scale['views']==120
assert scale["actualRowsDecoded"] <= scale["budget"]
pairs = list(logs["versions"].values())
assert len(pairs)==2


def med(record, sequence, key):

    a,b = [median(line[key] for line in side[sequence]) for side in pairs]
    return [record, a, b, round(100 * (b/a - 1),2)]


rows = [
    med("Archive · bytes","save","byteLength"),
    med("Write and verify · s","save","wallMs"),
    med("Encoder peak · MiB","save","peakKiB"),
    med("First presentation · ms","view","firstMs"),
    med("First 4M · ms","view","first4MMs"),
    med("Pinch to detail · ms","view","pinchLoadedMs"),
    med("Orbit to detail · ms","view","orbitLoadedMs"),
    med("Pinch · fps","view","pinchFps"),
    med("Orbit · fps","view","orbitFps"),
    med("Orbit p95 · ms","view","orbitP95Ms"),
    med("Viewer peak · MiB","view","peakMiB"),
]
for idx,denom in [(1,1000),(2,1024)]:
    for col in (1,2):
        rows[idx][col] /= denom

def line(values):
    return "| " + " | ".join(map(str,values)) + " |"

def fmt(x):
    return f"{x:,}" if isinstance(x,int) else f"{x:,.2f}"

output = ["# Reading the measurements", "",
  "[Download](https://github.com/Optimize3D/opt-format/releases/tag/v1.3.0)", "",
  "## A. Public campus patch · reproducible", "",
  f"{patch['pointCount']:,} 39-byte rows. {len(sample['trials'])//2} alternating runs per format. {sample['os']} {sample['machine']}, release CLI. Median wall times include process startup. The OS cache was left enabled. Both decoded PLY files matched the reference SHA-256 for every run.",
  "", "| Input | Bytes | Inspect index · ms | Full verify · ms | Restore PLY · ms |",
  "|---|---:|---:|---:|---:|"]
for version,v in sample["medians"].items():
    output.append(line(["OPT "+version, f"{int(v['bytes']):,}"] + [fmt(v[k]) for k in ('infoMs','verifyMs','decodeMs')]))
output += ["",
  "Run `python3 benchmarks/run.py target/release/opt` in the checkout. [Trial data](public.json). The same logical PLY was used. Only 1.3 also carries the registered-return directory. The compact sample has just four leaves. A tiny input emphasizes process overhead.", "",
  "## B. Large field recording · archived device results","",
  f"{logs['points']:,} points, {logs['device']}, {logs['display'][0]} × {logs['display'][1]}. Same 39-byte rows. Three save runs including verification with five workers. Four gesture runs per profile with the same camera and an ABBA sequence repeated twice. Warm state was allowed. The raw numeric observations are in [device.json](device.json). The field recording used here is separate from both downloadable samples.","",
  f"Same preview of {logs['preview']:,} points, same {logs['still']:,} at rest, {logs['moving']:,} in motion. {logs['steps']} replay steps, 4× pinch and a one-radian orbit. First presentation measures the viewer callback after a read request. Detail time measures the wait after input stops. Peak process memory excludes some GPU allocations.","",
  "| Median | OPT 1.2 | OPT 1.3 | Relative change |","|---|---:|---:|---:|"]
for name,a,b,d in rows:
    output.append(line([name,fmt(a),fmt(b),f"{d:+.2f}%"]))
output+=["","The largest improvements are in initial load and post-gesture refinement. The viewer peak and orbit p95 both increased.","","### Document-provider export","","Single runs, including copy time. LAZ uses a 0.1 mm grid with up to 0.05 mm observed difference per axis in this test. OPT preserves input coordinate bits. Field sets and writer paths differ. Use this table to budget transfer time.","","| Path | Bytes | Create · s | Copy · s | Total · s |","|---|---:|---:|---:|---:|"]
for fmt_name,r in logs["filePicker"].items():
    output.append(line([fmt_name,fmt(r["byteLength"])]+[f"{r[k]/1000:.3f}" for k in ["buildMs","copyMs","totalMs"]]))
output+=["","## C. More than 15 billion logical rows · directory experiment","",
 f"Read the directory of one real {campus['pointCount']:,}-point file. Repeat it across a 15 × 10 grid for {scale['logicalRows']:,} logical addresses. Bounds are translated and the physical blocks are shared. Each view linearly culls {scale['leaves']:,} leaf boxes in XY, ranks by level and distance, then schedules at most {scale['budget']:,} rows. This is a CPU microbenchmark on {sample['os']} {sample['machine']} (release), using 120 deterministic orthographic selections.",
 "",
 f"Directory size {scale['directoryBytes']:,} B. Median {scale['medianPlanMs']:.3f} ms, nearest-rank p95 {scale['p95PlanMs']:.3f} ms. One final selection read {scale['readBlocks']} blocks and decoded {scale['actualRowsDecoded']:,} rows in {scale['decodePlanMs']:.2f} ms. Highest logical ID read {scale['highestReadId']:,}. Selection excludes I/O, network, GPU upload and rendering. A directory timing cannot establish FPS for a full independent survey.","",
 "Download the six-station surface asset and run `cargo run --release --locked --example scale -- RTC360-campus-surface.opt`. [Source](../examples/scale.rs) · [Sorted timings](scale.json). One archive has a bounded JSON index. Split very large jobs into files before the 128 MiB limit. A real deployment should measure the full working set on the target storage device.","",
 "## Comparing versions","",
 "Keep the point order, coordinates, fields, correction models, display budgets and camera fixed. Record the input digest, codec version, compiler, device, thread count, memory definition, cache state, trials and medians. Compare decoded rows byte by byte. Use registered tags to check range and identity separately. Report filtered populations and measured error when a competing format needs quantization."]
(folder/"README.md").write_text("\n".join(output)+"\n",encoding='utf-8')
with (folder/"comparison.csv").open('w',newline='',encoding="utf-8") as f:
    w=csv.writer(f,lineterminator="\n")
    w.writerow(["metric","OPT 1.2","OPT 1.3","change_percent"])
    w.writerows(rows)
