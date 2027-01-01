# Reading the measurements

[Download](https://github.com/Optimize3D/opt-format/releases/tag/v1.3.0)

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

Download the six-station surface asset and run `cargo run --release --locked --example scale -- RTC360-campus-surface.opt`. [Source](../examples/scale.rs) · [Sorted timings](scale.json). One archive has a bounded JSON index. Split very large jobs into files before the 128 MiB limit. A real deployment should measure the full working set on the target storage device.

## Comparing versions

Keep the point order, coordinates, fields, correction models, display budgets and camera fixed. Record the input digest, codec version, compiler, device, thread count, memory definition, cache state, trials and medians. Compare decoded rows byte by byte. Use registered tags to check range and identity separately. Report filtered populations and measured error when a competing format needs quantization.
