# Registered profiles · English reference

[OPT 1.0–1.2](FORMAT.md) · [1.3 byte-plane tables in Korean](FORMAT.ko.md) · [Two writer examples](examples/registered.rs) · [Reader and repacker](examples/repack.rs)

Point position, output order and measurement identity are independent. Use `opt verify` on the release samples and compare against the published file digests before using the vectors as an oracle. The pinned crate, its lock file, test inputs and the rules below define the v1.3.0 reference behavior.

## Reading the container

1. Require the eight bytes `4f 50 54 43 01 03 0d 0a` at both ends. The 48-byte footer contains SHA-256 over the exact UTF-8 index, the index length as a little-endian u64, then the closing signature. Enforce the 128 MiB cap before allocating. The base container uses the [OPT scalar profile](FORMAT.md).
2. Require one station directory and one matching list of axis corrections. IDs are 1–256, with gaps allowed. A station carries an ID, job, UID, source key, full valid-return count, raster dimensions, sensor parameters and a column-major four-by-four transform. Pose translations occupy slots 12–14 in metres. Parse the JSON coefficients with correct binary64 rounding. A station ID is scoped to its job. A cropped archive retains original addresses.
3. Each stripe covers consecutive output rows. The default writer uses up to 1,048,576 rows per stripe and at most 32,768 rows per leaf. Leaf blocks are disjoint. In a large file, the first coarse leaves contain points with Morton ranks congruent to 4 modulo 8. All other points go to detail leaves. A Morton cell only controls membership. Spatial sorting never rounds the final coordinates. A small archive can have zero coarse blocks.
4. Cull leaves by their boxes. Use the physical offset, compressed byte count and CRC32C to check and decompress the selected Zstandard frame. The accepted decompressed size for n rows is 23n + 1 to 56n + 1 bytes. In 1.3 the original ordering is integrated in modes 8 and 9. Zero separate row-map bytes therefore indicates shared storage. A query reads candidate blocks and tests exact coordinates. Full verification requires all blocks.
5. Restore local addresses, binary words and world corrections. Merge by stripe-local row. Reject duplicates, out-of-range values and missing rows. The reader must consume predictor state even for skipped observations. All leaf state resets at the next frame.

## Layout

A registered logical PLY stores little-endian XYZ as three binary64 values in metres at bytes 0–23. The next four bytes are RGB and intensity. The u16 station number starts at 28. Zero-based absolute row and column are u32 at 30 and 34. Byte 38 holds the flags. The exact header is in [the writer](examples/registered.rs). A positive return may be dark or flagged as unreliable. The display bit is 4. A display mask is independent of file population.

A separate u64 tag carries the valid ordinal in the upper half. The lower half holds the measurement word. The source address is row × station width + column, using wide arithmetic. Valid ordinal enumerates finite observations before region or quality selection. An address difference is at least the corresponding ordinal difference. Both increase in station order. An output row number can change when filtering. Inspect `visit_registered` for lossless recovery. Retain the OPT file alongside any exported PLY if you need acquisition identity.

The initial 23 byte planes are n bytes each. For a word use bytes in ascending plane order, least significant first. Planes 0–3 encode output gaps, 4–7 address increment minus output increment, 8–11 the ZigZag of the shifted range difference, 12–13 station, 14–17 deltas of G, R−G, B−G and intensity, 18 flags, and 19–22 the change in address minus valid ordinal. Differences wrap at field width. A common shift follows, then sparse position corrections. Predict from the preceding raster row at the same column of the same station when available, else use the previous observation in the leaf. See [the bit-level reader](src/ray.rs) for the order of state updates.

### Mode 8 · RTC360

Bit 31 is the actual turn branch and bits 0–30 are the original positive finite binary32 range bits. For azimuth a and elevation e use the stored raster model, trigonometric tables and exact corrections. The angular coefficients in degrees generate the rows followed by the columns. The base64 correction stream records unsigned LEB128 triples of skip, sine bit XOR and cosine bit XOR relative to the pinned libm implementation. Advance past a corrected entry before counting the next skip. Use `registered_directory` and `encode_with_axes` to preserve the original tables on a different host.

The scanner-local point is `[(r cos e) sin a, (r cos e) cos a, r sin e]`. Keep these binary64 values when auditing the acquisition. The world predictor uses scanner input narrowed to binary32 then widened again, reflection, optional sweep correction and pose, in exactly the order in [ray.rs](src/ray.rs). Prediction is only an intermediate step.

### Mode 9 · RTC700 SCV10

Each ring stores its original four binary64 angular coefficients in a little-endian, base64-encoded table. Use `RayStation::scv10` and supply angular values in radians. The distance is stored as integer ticks of 0.0001 metre. The lower word is distance plus code times (42 × 65536). The code packs ZigZag local bit differences, with multipliers 1, 13 and 169 for X, Y and Z. The permitted signed differences are ±6, ±6, ±4. Keep the exact integer ticks. See [the profile decoder](src/scv10.rs) for ring bounds, the acquisition equation and signed corrections evaluated before the pose.

### Integrity and round trips

Use the canonical shift, all sparse steps and the exact operation grouping of the reference implementation. World corrections are differences of binary64 *bit patterns*, modulo 2⁶⁴. For each changed point read a gap followed by three unsigned LEB128 ZigZag words. Add the inverted differences to the predicted words. Decode the last three words completely and reject overflow.

Verify the SHA-256 of the ordered logical rows and the digest of the ordered little-endian tags for each stripe. The logical file digest covers the entire PLY header and reconstructed ordered rows. A physical SHA-256 also covers the station directory. Compare against a trusted external digest for file identity. An identity walk can fail after its last callback, so publish derived data only after its final success receipt.

## Interoperability vectors

- [Campus](samples/rtc360-campus.opt) tests real range bits, sparse raster addresses, an original pose and cross-platform axis corrections.
- [Synthetic writer](examples/registered.rs) exercises profiles 8 and 9, including high and low ranges. Generate these locally in an empty folder.
- [Round-trip tests](tests/registered.rs) cover row holes, source order, invalid tags, fixed output words, clipped regions and partial reads. [The campus test](tests/campus.rs) checks data and point identity for each row.
- [Selective reading](src/spatial.rs) returns original rows and XYZ. Source version 1.3.1 also provides registered_points for native ranges, RGBI, flags and scanner-local coordinates, paired with stations for source identity. An immutable RangeSource can supply the same bytes from external storage without a full conversion; see the [range fixture test](tests/campus.rs). Use an independent camera and a fixed budget to enumerate coarse and detail leaves. No renderer is needed to implement the container.
