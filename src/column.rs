//! Each scalar is an independent, bounded stream. A byte-plane stores the
//! little-endian bytes of *one* significance, never a numeric float cast.
use super::*;
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(super) struct Column {
    pub bytes: u32,
    pub crc: u32,
    pub(super) mode: u8,
}
pub(super) fn word(b: &[u8]) -> u64 {
    match b.len() {
        1 => b[0] as u64,
        2 => u16::from_le_bytes(b.try_into().unwrap()) as u64,
        4 => u32::from_le_bytes(b.try_into().unwrap()) as u64,
        8 => u64::from_le_bytes(b.try_into().unwrap()),
        _ => unreachable!(),
    }
}
fn planes(values: &[u64], w: usize, mode: u8) -> Vec<u8> {
    let n = values.len();
    let mut out = vec![0; n * w];
    let mut prev = 0u64;
    for (i, &v) in values.iter().enumerate() {
        // Wrapped signed delta in exactly w bytes (including overflows).
        let shift = 64 - 8 * w;
        let delta = ((v.wrapping_sub(prev) << shift) as i64) >> shift;
        let x = match mode {
            1 => v,
            2 => v ^ prev,
            _ => ((delta << 1) ^ (delta >> 63)) as u64,
        };
        for k in 0..w {
            out[k * n + i] = (x >> (8 * k)) as u8;
        }
        prev = v;
    }
    out
}
pub(super) fn pack(
    values: &[u64],
    w: usize,
    float: bool,
    enc: &mut zstd::bulk::Compressor<'_>,
) -> Result<(Column, Vec<u8>)> {
    let mut mode = if float { 2 } else { 3 };
    let mut bytes;
    if values.iter().all(|v| *v == values[0]) {
        mode = 0;
        bytes = values[0].to_le_bytes()[..w].to_vec();
    } else {
        // Independently select predictor with a short trial. Retain raw planes
        // when the full frame does not pay for itself.
        let sample = &values[..values.len().min(2048)];
        let mut best = usize::MAX;
        for m in [mode, 1] {
            let size = enc.compress(&planes(sample, w, m)).map_err(io)?.len();
            if size < best {
                best = size;
                mode = m;
            }
        }
        bytes = enc.compress(&planes(values, w, mode)).map_err(io)?;
        if bytes.len() >= w * values.len() {
            mode = 4;
            bytes = planes(values, w, 1);
        }
    }
    Ok((
        Column {
            mode,
            bytes: bytes.len() as u32,
            crc: crc32c::crc32c(&bytes),
        },
        bytes,
    ))
}
impl Column {
    pub fn reference() -> Self {
        Self {
            mode: 5,
            crc: 0,
            bytes: 0,
        }
    }
    pub fn derived(&self) -> bool {
        self.mode == 5
    }
    pub fn valid(&self, n: usize, w: usize) -> bool {
        let len = self.bytes as usize;
        match self.mode {
            0 => len == w,
            1..=3 => len > 0 && len <= n * w,
            4 => len == n * w,
            5 | 7 => len == 0 && self.crc == 0,
            6 => w == 4 && len > 0 && len <= 6 * n,
            _ => false,
        }
    }
    pub fn unpack(
        &self,
        b: &[u8],
        n: usize,
        w: usize,
        dec: &mut zstd::bulk::Decompressor<'_>,
    ) -> Result<Vec<u64>> {
        if !self.valid(n, w) || b.len() != self.bytes as usize || crc32c::crc32c(b) != self.crc {
            return Err("OPT damaged attribute".into());
        }
        if self.mode == 0 {
            return Ok(vec![word(b); n]);
        }
        let decoded;
        let p = if self.mode == 4 {
            b
        } else {
            decoded = dec.decompress(b, n * w).map_err(io)?;
            if decoded.len() != n * w {
                return Err("OPT invalid plane length".into());
            }
            &decoded
        };
        // Specialize the plane width once per block. With no predictor the
        // four lanes can be transposed independently. Delta predictors must
        // still process every predecessor, including unselected slots.
        fn decode<const W: usize>(p: &[u8], n: usize, mode: u8) -> Vec<u64> {
            let mut out = vec![0u64; n];
            for (k, lane) in p.chunks_exact(n).take(W).enumerate() {
                for (v, &b) in out.iter_mut().zip(lane) {
                    *v |= u64::from(b) << (k * 8);
                }
            }
            let mut prev = 0u64;
            if mode == 2 {
                for v in &mut out {
                    prev ^= *v;
                    *v = prev;
                }
            } else if mode == 3 {
                for v in &mut out {
                    let x = *v;
                    prev = prev.wrapping_add((x >> 1) ^ 0u64.wrapping_sub(x & 1))
                        & (u64::MAX >> (64 - W * 8));
                    *v = prev;
                }
            }
            out
        }
        let out = match w {
            1 => decode::<1>(p, n, self.mode),
            2 => decode::<2>(p, n, self.mode),
            4 => decode::<4>(p, n, self.mode),
            8 => decode::<8>(p, n, self.mode),
            _ => return Err("Invalid OPT plane width".into()),
        };
        Ok(out)
    }
}
