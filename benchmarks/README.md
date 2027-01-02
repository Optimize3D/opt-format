# Reading the measurements

[Download](https://github.com/Optimize3D/opt-format/releases/tag/v1.3.0)

## Public file sizes

The comparison uses **104,122,964 points** from the [campus sculpture](../samples/README.md) scanned with a Leica RTC360.

| Format | File size | Saved with OPT 1.3 |
|---|---:|---:|
| Binary PLY | 4.06 GB | 92.9% |
| E57 | 3.42 GB | 91.6% |
| OPT 1.3 | 288.78 MB | — |

All three files restored the same binary64 XYZ coordinates, RGB, intensity, station ID, row and column indices and flags for every point in order. E57 used extension fields for station ID and flags.

Savings depend on this dataset and encoding settings. OPT 1.3 used scanner ranges and an angular model unavailable from ordinary XYZ alone.

Savings = 100 × (1 − OPT 1.3 bytes / baseline bytes), calculated before rounding. GB and MB are decimal. The reference is the PLY decoded from the published OPT, so the test checks round-trip preservation of its point fields. It does not establish accuracy against an independent survey.

### Payloads and exact sizes

[Campus sculpture](../samples/README.md) and [small patch](../samples/rtc360-campus.opt), in acquisition order. Sizes include headers, directories and padding. [Exact byte counts](formats.json).

| Format | Payload | Sculpture · 104,122,964 pts · MB | Patch · 116,173 pts · MB |
|---|---|---:|---:|
| PLY · binary | XYZ + RGB | 2,811.32 | 3.137 |
| E57 | XYZ + RGB | 2,823.17 | 3.153 |
| OPT 1.2 | XYZ + RGB | 2,177.93 | 3.093 |
| E57 | All PLY fields | 3,424.88 | 3.664 |
| PLY · binary | All PLY fields | 4,060.80 | 4.531 |
| OPT 1.2 | All PLY fields | 2,094.57 | 3.019 |
| OPT 1.3 | All fields + range and angular model | 288.78 | 0.141 |

MB = 1,000,000 bytes. Compare the first three rows directly. The remaining rows preserve extra survey fields.

- **XYZ + RGB** uses three binary64 coordinates and three 8-bit colours. Binary little-endian PLY uses 27 bytes per row. E57 uses one unstructured Cartesian scan, double precision and unsigned 8-bit channels with the Rust e57 0.11.15 writer. No coordinate quantization. Scaled integers, different colour depths or scan structures can change the result.
- **All PLY fields** adds intensity, station ID, row, column and flags (39 bytes per point). OPT 1.2 encodes each PLY independently. The smaller field set produced a larger OPT 1.2 archive here. Field selection changes the encoded layout.
- **Full E57** uses the same single Cartesian scan with intensity, rowIndex and columnIndex plus custom `opt:stationId` and `opt:flags`. Integer bounds follow observed minima and maxima, so the sculpture uses 8, 13, 14, 3 and 8 bits respectively. Readers that skip extensions can lose the station and flag values. The XYZ + RGB row above omits all five attributes.
- **OPT 1.3** is the downloaded registered file. It restores the 39-byte rows and also retains scanner measurements. It cannot be regenerated from XYZ and RGB alone.
- **Verification** covered all records in both samples. E57 passed page CRC checks and readback in the same library. Every XYZ bit and RGB byte matched in order. Full E57 also matched every extra integer field. OPT verification checked the SHA-256 of the corresponding PLY. These are storage results. The Galaxy Tab timings below come from another recording.

### Reproduce file sizes

Run from the root with the v1.3.0 CLI as `opt` on PATH and a stable Rust toolchain. The [standalone helper](formats.rs) expects only the two published little-endian layouts. Check the OPT digest against [SHA256SUMS](../samples/SHA256SUMS) first. Use a fresh output directory with 20 GB available for the larger case. Repeat with `src=samples/rtc360-campus.opt` and a new output directory for the patch.

```sh
src=RTC360-campus-surface.opt
work=$(mktemp -d)
cargo new --bin --edition 2021 --vcs none "$work/formats"
cp benchmarks/formats.rs "$work/formats/src/main.rs"
cargo add --manifest-path "$work/formats/Cargo.toml" e57@=0.11.15
cargo build --release --manifest-path "$work/formats/Cargo.toml"
helper="$work/formats/target/release/formats"
opt verify "$src"
opt decode "$src" "$work/all.ply"
"$helper" "$work/all.ply" "$work/rgb.ply"
"$helper" "$work/all.ply" "$work/rgb.e57"
"$helper" "$work/all.ply" "$work/full.e57" --full
opt encode "$work/all.ply" "$work/all.opt"
opt encode "$work/rgb.ply" "$work/rgb.opt"
opt verify "$work/all.opt"
opt verify "$work/rgb.opt"
wc -c "$src" "$work"/*.ply "$work"/*.e57 "$work"/*.opt
```

## A. Public campus patch · reproducible

116,173 39-byte rows. 6 alternating runs per format. Darwin arm64, release CLI. Median wall times include process startup. The OS cache was left enabled. Both decoded PLY files matched the reference SHA-256 for every run.

| Input | Bytes | Inspect index · ms | Full verify · ms | Restore PLY · ms |
|---|---:|---:|---:|---:|
| OPT 1.2 | 3,019,278 | 6.25 | 15.95 | 23.43 |
| OPT 1.3 | 141,463 | 5.85 | 16.93 | 22.86 |

Run `python3 benchmarks/run.py target/release/opt` in the checkout. [Trial data](public.json). The same logical PLY was used. Only 1.3 also carries the registered-return directory. The compact sample has just four leaves. A tiny input emphasizes process overhead.

## B. Large field recording · archived device results

104,122,964 points, SM-T870 Android 13, Adreno 650, 1846 × 1324. Same 39-byte rows. Three save runs including verification with five workers. Four gesture runs per profile with the same camera and an ABBA sequence repeated twice. Warm state was allowed. The raw numeric observations are in [device.json](device.json). The field recording used here is separate from both downloadable samples.

Same preview of 98,307 points, same 4,000,000 at rest, 444,445 in motion. 120 replay steps, 4× pinch and a one-radian orbit. First presentation measures the viewer callback after a read request. Detail time measures the wait after input stops. Peak process memory excludes some GPU allocations.

| Median | OPT 1.2 | OPT 1.3 | Relative change |
|---|---:|---:|---:|
| Archive · bytes | 2,318,161,388 | 288,396,956 | -87.56% |
| Write and verify · s | 43.78 | 32.92 | -24.80% |
| Encoder peak · MiB | 340.29 | 308.63 | -9.30% |
| First presentation · ms | 273.87 | 136.31 | -50.23% |
| First 4M · ms | 1,748.35 | 876.39 | -49.87% |
| Pinch to detail · ms | 541.24 | 249.80 | -53.85% |
| Orbit to detail · ms | 308.11 | 141.88 | -53.95% |
| Pinch · fps | 56.98 | 58.69 | +2.99% |
| Orbit · fps | 58.45 | 59.50 | +1.79% |
| Orbit p95 · ms | 17.13 | 17.22 | +0.50% |
| Viewer peak · MiB | 462.81 | 491.50 | +6.20% |

The largest improvements are in initial load and post-gesture refinement. The viewer peak and orbit p95 both increased.

### Document-provider export

Single runs, including copy time. LAZ uses a 0.1 mm grid with up to 0.05 mm observed difference per axis in this test. OPT preserves input coordinate bits. Field sets and writer paths differ. Use this table to budget transfer time.

| Path | Bytes | Create · s | Copy · s | Total · s |
|---|---:|---:|---:|---:|
| OPT 1.3 | 288,396,956 | 29.018 | 0.479 | 29.497 |
| OPT 1.2 | 2,094,563,035 | 40.822 | 5.320 | 46.142 |
| LAZ | 473,991,663 | 42.970 | 0.785 | 43.755 |

## C. More than 15 billion logical rows · directory experiment

Read the directory of one real 104,122,964-point file. Repeat it across a 15 × 10 grid for 15,618,444,600 logical addresses. Bounds are translated and the physical blocks are shared. Each view linearly culls 476,850 leaf boxes in XY, ranks by level and distance, then schedules at most 1,000,000 rows. This is a CPU microbenchmark on Darwin arm64 (release), using 120 deterministic orthographic selections.

Directory size 45,777,600 B. Median 0.447 ms, nearest-rank p95 0.549 ms. One final selection read 31 blocks and decoded 989,514 rows in 80.72 ms. Highest logical ID read 15,618,443,186. Selection excludes I/O, network, GPU upload and rendering. A directory timing cannot establish FPS for a full independent survey.

Download the six-station surface asset and run `cargo run --release --locked --example scale -- RTC360-campus-surface.opt`. [Source](../examples/scale.rs) · [Sorted timings](scale.json). One archive has a bounded JSON index. The writer also limits blocks using a conservative estimate of 160 + 56 × (property count + 1) bytes per block. For the 11-field registered layout, 32,768-row blocks give an upper estimate of 161,319 blocks or 5.29 billion rows before this guard; partially filled blocks and station/model limits can reduce the usable maximum. This is a calculation, not a measured capacity. Split very large jobs into files before the 128 MiB limit. A real deployment should measure the full working set on the target storage device.

## Interoperability and future evaluation

The published comparison uses a single unstructured Cartesian E57 scan, not a native structured, per-station E57 or independent Cyclone readback. The LAZ device run uses a coordinate grid and a different field set. Neither establishes a matched COPC comparison. Future tests should use identical source population, field semantics, coordinate precision, source order, and independent readers; report storage, index overhead, partial-read bytes, first view, full decode, peak RAM and any coordinate or metadata differences. Report HTTP and GPU results separately. A benchmark of one repeated directory is not evidence of a fully independent billion-point deployment.

## Comparing versions

Keep the point order, coordinates, fields, correction models, display budgets and camera fixed. Record the input digest, codec version, compiler, device, thread count, memory definition, cache state, trials and medians. Compare decoded rows byte by byte. Use registered tags to check range and identity separately. Report filtered populations and measured error when a competing format needs quantization.
