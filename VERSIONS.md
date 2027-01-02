# Versions and compatibility

| Format on disk | Reference reader v1.3.x | Writer | What to keep |
|---|---|---|---|
| 1.0 | Read legacy | Legacy reader profile | Original bytes |
| 1.1 | Read legacy | Legacy labels and updates | Source plus edits |
| 1.2 | Read, verify, query | Generic PLY or generated scalar rows | Decoded PLY and archive |
| 1.3 | Read, verify, query, registered return walk | Registered raster or ring profile | Original OPT with ray directory |

A version tag identifies an immutable **software release**. The five bytes `OPTC` followed by major version 1, the following minor byte and CR LF identify the **wire profile**. Test the signatures at both ends. A reader should reject unsupported versions and modes. For generic PLY export the original header and restored point values are the baseline. An additional profile is needed to preserve native range words, station-local addresses and station metadata.

### Upgrade policy

- Patches may fix performance or diagnostics while preserving compatibility and logical rows. Publish new checksums for new binary builds.
- A new backwards-readable storage mode receives a new wire minor and vectors. Carry forward archived test inputs and run the reader against past releases. A breaking change in the container needs a new major version.
- Use immutable tags, matching release notes and versioned samples. Keep the current overview and the tagged documentation. A stable point identity combines a dataset revision, station identity and address.
- Keep the set of points fixed when testing a new writer. Confirm point counts, full coordinate bits, point fields and measured ranges independently. A different registration or export mask produces a different stream.

### v1.3.1

- Fix non-monotonic scalar leaf row maps; validate range and uniqueness without changing the stored order or point bits.
- Expose exact registered leaf observations and station directory; retain the existing XYZ-only API.
- Add immutable byte-range source and complete logical verification APIs. Network transport and cache/version policy remain application responsibilities.
- No changes to wire profiles, prior samples or v1.3.0 release artifacts. The [v1.3.1 binary release](https://github.com/Optimize3D/opt-format/releases/tag/v1.3.1) provides verified Windows x64, Linux x64 and macOS arm64 CLI archives and checksums.

### v1.3.0

First public reference release. Profiles 8 and 9 embed addresses and original measurements in indexed blocks. Archive samples, test vectors, spatial leaf access, Rust, C, Python, CLI and measurements are included. The crate is installed from a source checkout. Code versioning follows semantic versioning. The file extension is `.opt`.

### Release steps for maintainers

Review a clean, isolated checkout. Run the locked release tests, inspect the sample attribution and header, and check the release archive allowlist. Keep source archives and return IDs free of identifying project information. Test both registered profiles and existing files before tagging. Use a fresh release tag matching Cargo.toml and a fresh Pages deployment. Include per-file SHA-256 values and record any new read limits. Retain previous downloads for reproducible research.
