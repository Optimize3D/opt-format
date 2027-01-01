# OPT 1.2 interoperability profile

The [registered scanner profiles](REGISTERED_13.md) extend this container with OPT 1.3, mode 8 for RTC360 and mode 9 for RTC700. The following rules describe generic PLY encoding and OPT 1.0–1.2.

This document describes the point stream accepted by this implementation. Multi-byte integers are unsigned little-endian unless specified. Byte offsets start at zero. SHA-256 hashes of byte streams have no newline or terminator. Hex text emitted by the writer is lowercase. All encoded byte lengths exclude padding. There is no alignment padding between columns.

## Container layout

| Order | Size | Meaning |
|---|---:|---|
| Signature | 8 | Hex 4F 50 54 43 01 vv 0D 0A where vv = 00, 01 or 02 |
| Base payload | variable | Stripe order, then block order, then column order |
| Replacement payloads | variable | One optional active label column per block in the same traversal order |
| Index | N | UTF-8 JSON with exact round-tripping f64 numbers |
| Index digest | 32 | Raw SHA-256 of the stored JSON bytes |
| Index length | 8 | N |
| Signature | 8 | Exact copy of the first eight bytes |

Read the last 48 bytes. Require N ≤ 134217728 and N ≤ file length − 56. Check the first and last signatures, then the index digest before parsing. All base columns are contiguous from offset 8. All replacement columns follow immediately. Their final end must equal the index start. Reject unknown versions and unsupported column modes. The writer emits 1.2. Version 1.0 has no patches. Version 1.1 adds patch data. Coarse prefixes, vector palettes, continuation states and the stripe root use 1.2.

## Logical rows

The exact UTF-8 PLY header including the final newline is stored as the JSON string **header**. Use the decoded UTF-8 bytes for all logical digests. One nonempty binary_little_endian 1.0 vertex element with at most 256 distinct scalar names is accepted. Require x, y and z with finite numeric values. No face element, lists or trailing payload. Row stride ≤ 1024 bytes. Header ≤ 4194304 bytes. Supported types are char/uchar, short/ushort, int/uint, float and double, with int8/uint8, int16/uint16, int32/uint32, float32 and float64 aliases. Restore the original scalar bits and property order.

When present, source_index_low and source_index_high must both be uint32. Combine the low word with the high word shifted left by 32. The same pairing applies separately to edit_address_low and edit_address_high. Fallback identity uses one integer source_index, sourceIndex, source_idx or original_index property, else the original row ordinal. IDs in example responses are decimal strings to avoid lossy floating-point conversions. The codec preserves duplicates and makes no uniqueness claim about user-assigned IDs.

## Index and addressing

- **sha256** normally commits to all logical PLY bytes in original order, including the header. The alternative stripe_root scheme is below.
- **rules** has one null or predictor per PLY property, indexed from zero. A proposed predictor applies only in a block with mode 5 for the property.
- **stripes** covers consecutive original rows with no gaps. Each entry holds first (global row ordinal), n (1 through 1048576), blocks and optional proof, groups and coarse. A stripe's decoded payload fits 96 MiB. A proof is the SHA-256 hex of that stripe's complete original-order row bytes, excluding the header.
- **blocks** partition a stripe spatially. Each block contains offset, n (1 through 65536), bounds, columns and optional model and patch. The first column is a uint32 stripe-relative destination index per encoded point. Every destination must occur exactly once across the stripe. Subsequent columns follow the PLY property sequence.
- **bounds** uses lo and hi arrays of three f64 values. Minima and maxima must exactly match decoded XYZ. Query bounds are inclusive. **groups** are the componentwise unions of consecutive batches of at most eight blocks. If missing, recompute. **coarse** is a count of initial blocks, zero when absent. A nonzero prefix covers floor((n+3)/8) stripe rows. The writer visits sorted Morton positions 4,12,20,… before the remaining points. Decoding uses the stored permutation regardless of sort strategy.
- **preview** is optional padded standard Base64 with up to 65536 records of nine bytes. Each record contains three signed little-endian int16 positions and three RGB bytes. The XYZ origin is the global bounding box midpoint. Divide by 32767 and multiply by half the maximum global span, floored before halving at 0.000001. This approximation has no authority over identity or editing.

## Column transforms

A column descriptor contains mode (u8), bytes (u32) and crc (u32). Compute CRC32C over the exact stored bytes before any transformation. The row map has width four. The other scalar widths are given by the header. For width W and block count n, a byte-plane buffer has W consecutive planes of n bytes each, least significant plane first. Reconstruct word i by OR-ing plane[k][i] shifted left by 8k. Interpret transformed words modulo 2^(8W). Reset the previous word to zero at the start of each column.

| Mode | Stored data and inverse transform |
|---:|---|
| 0 | One W-byte literal repeated n times |
| 1 | Zstandard frame yielding n×W raw byte planes |
| 2 | Zstandard byte planes, XOR each word with the previous reconstructed word |
| 3 | Zstandard byte planes, unzigzag x as (x >> 1) XOR −(x AND 1), add the previous reconstructed word and wrap |
| 4 | Uncompressed raw byte planes |
| 5 | No data, CRC zero. Evaluate the block's property predictor |
| 6 | Zstandard palette of three consecutive raw uint32 scanner components |
| 7 | Empty continuation of mode 6, CRC zero, exactly two per vector |

Modes 1–3 have at most n×W compressed bytes and exactly n×W decoded bytes. Mode 6 occupies at most 6n bytes before and after decompression. Its first n bytes are low palette indices and the next n are high bytes. The remainder is an array of 12-byte triples. Validate every index. Vector slots must match the consecutive raw components named by an unscaled affine rule.

## Predictors and surfaces

A rule is the JSON string Row, an object with Copy mapped to a property index, or an object with Affine mapped to src, scale, weights and offset. Row emits the low 32 bits of the original global ordinal. Copy copies raw low bits. Affine reads three source words as signed int32 multiplied by the three scale factors, or as IEEE float32 promoted to float64 when scale is null. For point p and weights w the prediction is the binary64 bit pattern of ((p0×w0 + p1×w1) + p2×w2) + offset. All rule dependencies must have null rules. The encoder requires bit equality on every point of the block before omitting any column.

A model has axis j in 0…2 and one surface variant. Restore the two other coordinates first. Call the values along (j+1)%3 and (j+2)%3 x and y. XOR the axis residual with the bit pattern of the predicted coordinate in its declared float precision. Nonfinite binary64 predictions use zero bits. Use binary64 operations in the indicated order without fused multiply-add.

- Plane [a,b,c] computes a + b×x + c×y.
- Curved [a,b,c,d,e,f] computes a + b×x + c×y + d×x×x + e×x×y + f×y×y.
- Cylinder has along_first, center [u,v], radius2 and lower. Use d = (y if along_first else x) − u. Compute r = sqrt(max(0, radius2 − d×d)). The prediction is v − r for lower and v + r otherwise.

The model cannot coexist with a derived XYZ component. The encoder stores a model only when the compressed residual including model overhead is smaller. Plane fitting and predictor selection are encoder choices.

## Patches and integrity

A patch contains offset and column. It replaces one int32 semantic label in the original encoded block order, using modes 0–4. The label name must be unambiguous among label, semantic, semantic_label, class, class_id and classification. Predictors cannot depend on that column. Audit the superseded base column's CRC as well. This release reads such files and writes fresh streams from PLY.

When **stripe_root** is present, sha256 is empty. Hash the ASCII domain string `suite.opt.stripes.v1`, then the 32-byte SHA-256 digest of the original header, then for each stripe its first and n as two uint64 values followed by its 64 ASCII proof characters. Verify every stripe independently. The reader computes a fresh logical SHA for restored output.

Optional **continuations** accelerate flat SHA verification of the 120-byte scanner layout defined by `src/bootstrap.rs`. A writer may always omit them. Each 104-byte entry describes SHA-256 immediately before one stripe. It stores eight little-endian uint32 chaining words, a little-endian uint64 completed-block count, a one-byte buffered length and 63 bytes of zero-padded tail. Check the count and tail length against the absolute logical offset. Anchor the first state in the actual header, check every adjacent transition by recomputation and compare the final digest with sha256. Implementations without parallel SHA can recompute the logical digest sequentially. Never treat checkpoint bytes as independent evidence.

Inspecting an index and reading an XYZ query cannot establish whole-file integrity. A full audit validates the index and every payload independently of the preview. The digest is unkeyed. For authenticity use a trusted external source of digests.
