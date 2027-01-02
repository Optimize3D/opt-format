# OPT point cloud format

[한국어](README.ko.md) · [Releases](https://github.com/Optimize3D/opt-format/releases/latest) · [Wire format](FORMAT.md) · [OPT 1.3](REGISTERED_13.md) · [Benchmarks](benchmarks/README.md)

OPT stores point clouds as independently compressed spatial blocks. Its index lets a reader skip blocks outside a view, start with a coarse representation of large clouds and fetch the remaining observations as needed. An application can recover the original point order, attributes and coordinate bits.

The scalar profile accepts generic point clouds from terrestrial or airborne lidar, mobile mapping and photogrammetry. Registered profiles also preserve the original measurement address and distance when provided. The [국립목포해양대 캠퍼스 조형물](samples/README.md) uses a Leica RTC360.

## Quick start

Download the [CLI for your platform](https://github.com/Optimize3D/opt-format/releases/latest) and [campus sample](https://github.com/Optimize3D/opt-format/releases/download/v1.3.0/rtc360-campus.opt). From their directory, run the following. Use `./opt` on macOS and Linux or `.\\opt.exe` in PowerShell.

```sh
./opt --version
./opt info rtc360-campus.opt
./opt verify rtc360-campus.opt
./opt query rtc360-campus.opt 1.4 -1.9 -1.15 1.8 -1.45 -0.91
./opt decode rtc360-campus.opt patch.ply
```

The sample contains **116,173 points**. The box matches **42**. Inspect the first return’s source grid, range bits and valid ordinal. IDs in JSON can be decimal strings. Keep their full integer precision. The CLI writes JSON to stdout and errors to stderr. For a full audit use `verify`. A query checks the selected blocks only. Choose fresh output names.

### Pick the writing profile

| Input | Write | Read |
| --- | --- | --- |
| Scalar point cloud, any sensor | `opt encode points.ply points.opt` → OPT 1.2 | `opt decode points.opt restored.ply` |
| Registered observations with ray addresses | OPT 1.3 with [Rust](examples/registered.rs) | [Original addresses and measurements](examples/repack.rs) |
| Existing OPT 1.0–1.3 | Keep the source file for provenance | `info`, `verify`, `query`, `decode` |

The generic writer accepts binary little-endian PLY 1.0 with a single scalar vertex element and XYZ. Try terrestrial scans, drone photogrammetry, mobile mapping, or synthetic data. Preserve all supported scalar fields. For the registered profile, supply the original measurement metadata to the writer. A PLY export does not contain those extra tags. Preserve the 1.3 archive to keep scanner evidence.

### Build from source

Install current stable 64-bit Rust (edition 2024), a C compiler and Python 3.11+ for the examples. On Windows use the 64-bit MSVC toolchain and Visual C++ build tools. The first build downloads the locked crates.

```sh
cargo build --release --locked
cargo test --release --locked
python3 examples/read.py target/release/opt
cargo run --locked --release --example repack -- target/roundtrip.opt
cargo run --locked --release --example registered -- target
python3 benchmarks/run.py target/release/opt
```

The Rust examples need an empty destination or unused names. They check both registered profiles, header, row bytes and return tags. Synthetic records are created locally. Use [the C header](include/opt.h) with the cdylib or the [Rust library](src/lib.rs) with a path dependency. For large files use a 64-bit process and stream blocks. Restrict resources and use a sandbox for untrusted data.

### Spatial and range-source SDK (1.3.1)

Release 1.3.1 fixes scalar leaf access when Morton order differs from acquisition order. It does not change wire profiles 1.0–1.3 or the immutable v1.3.0 downloads. Download the updated CLI or build this checkout to use the new Rust APIs.

Use `SpatialIndex::leaves()` for bounds and point counts, `points()` for positions and output rows, or `registered_points()` for exact retained scanner addresses, native ranges, local and registered coordinates, RGBI and flags. Resolve each returned station ID against `stations()`; an output row is not a persistent scanner identifier.

`SpatialIndex::open_source()` accepts a thread-safe, immutable [RangeSource](src/spatial.rs) implementation. Opening reads the signature, footer and full JSON index. Leaf access then reads the selected payload only. For HTTP, the application must pin an immutable version or strong ETag, require exact 206 Content-Range responses and reject short or changed objects. The codec ships a source interface, not an HTTP client, browser viewer or multilevel LOD scheduler. `SpatialIndex::verify()` reads the complete logical stream. Partial reads are not whole-file authenticity checks.

See the [registered vector tests](tests/campus.rs) for a byte-range adapter and exact attribute comparison. The C API currently exposes basic file operations; the new range and observation interfaces are Rust APIs.

## Measurements

### How much space does OPT 1.3 save?

The comparison uses **104,122,964 points** from the [campus sculpture](samples/README.md) scanned with a Leica RTC360.

| Format | File size | Saved with OPT 1.3 |
|---|---:|---:|
| Binary PLY | 4.06 GB | 92.9% |
| E57 | 3.42 GB | 91.6% |
| OPT 1.3 | 288.78 MB | — |

All three files restored the same binary64 XYZ coordinates, RGB, intensity, station ID, row and column indices and flags for every point in order. E57 used extension fields for station ID and flags.

Savings depend on this dataset and encoding settings. OPT 1.3 used scanner ranges and an angular model unavailable from ordinary XYZ alone. [Settings and reproduction](benchmarks/README.md#public-file-sizes)

### Separate Galaxy Tab S7 trials

| Test | OPT 1.2 | OPT 1.3 |
|---|---:|---:|
| Storage · Galaxy Tab S7 | 2,318.16 MB | 288.40 MB |
| Write and verify | 43.78 s | 32.92 s |
| First presentation | 273.87 ms | 136.31 ms |
| Refine after pinch | 541.24 ms | 249.80 ms |
| Viewer process peak | 462.81 MiB | 491.50 MiB |

Matched device trials used 104,122,964 rows. See [method and runs](benchmarks/README.md) for gesture budgets, cache conditions, latency, frame rates and memory trade-offs. The [reproducible benchmark](benchmarks/run.py) uses the small public file independently.

### Indexing views with more than 15 billion addresses

The [국립목포해양대 캠퍼스 조형물](samples/README.md) has 104,122,964 points and 3,179 leaves. The [scale experiment](examples/scale.rs) repeats this directory at 150 positions. Over 120 views, selecting candidate blocks for 15,618,444,600 logical addresses took a median of 0.447 ms. Decoding 989,514 actual points in the last view took 80.72 ms. These are CPU measurements using one shared physical archive. This is not a single 15.6-billion-point archive or a network/GPU benchmark. The current writer has a 128 MiB index budget and a conservative block-count guard; split oversized surveys into archives. See [limitations](benchmarks/README.md) before quoting these results.

## Laboratory

OPTLab at Mokpo National Maritime University (국립목포해양대학교), Republic of Korea develops Optimize3D. The lab uses OPT for point cloud measurement, archiving and view-dependent visualization. [Research enquiries and feedback](https://github.com/Optimize3D/opt-format/issues)

[Campus data and attribution](samples/README.md) · [How to reproduce the numbers](benchmarks/README.md) · [Compatibility](VERSIONS.md) · [Citation](CITATION.cff) · [Contributing](CONTRIBUTING.md)

## Licensing

The code, examples and format documentation are licensed under [Apache-2.0](LICENSE). The [campus sample terms](samples/README.md#use-and-attribution) apply separately to the measurements and their preview. See the [dependency inventory](DEPENDENCIES.md) and [C API](include/opt.h).
