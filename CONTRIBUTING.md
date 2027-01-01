# Contributing

Start an [issue](https://github.com/Optimize3D/opt-format/issues) with the profile number, codec version, OS, compiler, expected outcome and short reproduction. Attach a synthetic failing test or a link to a public sample with an exact hash. Inspect metadata for site coordinates, scan names and personal details before sharing. Report exploitable defects through private vulnerability reporting.

For a change, fork the project, run `cargo fmt --all -- --check`, `cargo test --release --locked`, `cargo test --release --locked --no-default-features --test registered` and the [conformance steps](README.md). Document the effect on readers and add a regression test for data loss or interoperability changes. For a new wire profile add an independent test vector, reconstruction rules, bounds, numeric edge cases and explicit behavior for unsupported readers. Use Issue discussions for naming conventions and optional properties.

Keep all test inputs redistributable. A bug fix should include the smallest reproducible case. A performance claim should list input size, fields, point selection, warm-up, model, version, repetition count, timing boundaries, memory definition and reconstruction error. Report unsatisfactory results as well.

The public project covers the OPT file, codec, verification, benchmarks and reader examples. Contributions to the software and technical documentation are accepted under Apache-2.0. The field measurements have their own [terms](samples/README.md#use-and-attribution).
