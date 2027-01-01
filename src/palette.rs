//! Repeated scanner directions are keys of three raw words. Never round,
//! normalize, or infer a normal from another point.
use super::*;
use std::collections::HashMap;

pub(super) fn candidate(rules: &[Option<Rule>]) -> Option<usize> {
    rules.iter().find_map(|r| match r {
        Some(Rule::Affine {
            src: [a, b, c],
            scale: None,
            ..
        }) if *b == a + 1 && *c == a + 2 => Some(*a),
        _ => None,
    })
}

pub(super) fn pack(
    l: &Layout,
    raw: &[u8],
    order: &[(u64, u32)],
    k: usize,
    enc: &mut zstd::bulk::Compressor<'_>,
) -> Result<Option<Vec<u8>>> {
    let n = order.len();
    let mut ids = HashMap::<[u8; 12], u16>::with_capacity(n / 5);
    let mut table = vec![0; 2 * n];
    let start = l.offsets[k];
    for (i, &(_, j)) in order.iter().enumerate() {
        let row = part(raw, l.stride, j);
        let triple: [u8; 12] = row[start..start + 12].try_into().unwrap();
        if ids.len() >= n / 3 {
            return Ok(None);
        }
        let next = ids.len() as u16;
        let id = *ids.entry(triple).or_insert_with(|| {
            table.extend(triple);
            next
        });
        table[i] = id as u8;
        table[n + i] = (id >> 8) as u8;
    }
    let packed = enc.compress(&table).map_err(io)?;
    Ok((packed.len() < n * 6).then_some(packed))
}
pub(super) fn decode(
    packed: &[u8],
    n: usize,
    dec: &mut zstd::bulk::Decompressor<'_>,
) -> Result<Vec<u8>> {
    let data = dec.decompress(packed, n * 6).map_err(io)?;
    if data.len() <= n * 2 || !(data.len() - n * 2).is_multiple_of(12) {
        return Err("Invalid OPT vector table".into());
    }
    Ok(data)
}
pub(super) fn row(data: &[u8], n: usize, i: usize) -> Result<&[u8]> {
    let index = data[i] as usize + ((data[i + n] as usize) << 8);
    let at = 2 * n + index * 12;
    data.get(at..at + 12)
        .ok_or_else(|| "Invalid OPT vector reference".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_keys_are_bitwise_and_bad_references_fail() {
        let n = 48;
        let l = layout(b"ply\nformat binary_little_endian 1.0\nelement vertex 48\nproperty float x\nproperty float y\nproperty float z\nend_header\n").unwrap();
        let keys = [0u32, 0x8000_0000, 0x7fc0_0001, 0x7fc0_0002];
        let mut raw = vec![];
        for i in 0..n {
            raw.extend(keys[i % keys.len()].to_le_bytes());
            raw.extend(42u64.to_le_bytes());
        }
        let order = (0..n as u32).rev().map(|i| (0, i)).collect::<Vec<_>>();
        let mut enc = zstd::bulk::Compressor::new(1).unwrap();
        let mut dec = zstd::bulk::Decompressor::new().unwrap();
        let packed = pack(&l, &raw, &order, 0, &mut enc).unwrap().unwrap();
        let mut data = decode(&packed, n, &mut dec).unwrap();
        for (i, &(_, j)) in order.iter().enumerate() {
            assert_eq!(row(&data, n, i).unwrap(), part(&raw, 12, j));
        }
        data[0] = 255;
        assert!(row(&data, n, 0).is_err());
    }
}
