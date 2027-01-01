//! Mode 9 preserves the native SCV10 integer ticks and per-ring angular
//! parameters. No RTC360 raster approximation or float range conversion.
use super::*;
pub(super) const MODE: u8 = 9;
// The smallest multiple of 2^16 above 2,700,000 keeps the two low
// range planes independent of platform-specific corrections.
const RADIX: u32 = 42 << 16;
const _: () = assert!((13_u64 * 13 * 9) * RADIX as u64 <= 1u64 << 32);

impl Station {
    /// Each native SCV10 row carries azimuth, dome span and two increments in radians.
    pub fn scv10(
        id: u16,
        uid: String,
        job: String,
        source_key: String,
        returns: u64,
        cols: u32,
        rings: &[[f64; 4]],
        pose: [f64; 16],
    ) -> Result<Self> {
        if rings.is_empty() || rings.len() > 65536 {
            return Err("OPT SCV10 rows".into());
        }
        let mut data = Vec::with_capacity(rings.len() * 32);
        for ring in rings {
            for x in ring {
                data.extend_from_slice(&x.to_le_bytes());
            }
        }
        Ok(Self {
            id,
            uid,
            job,
            source_key,
            returns,
            cols,
            rows: rings.len() as u32,
            scv10_rings: Some(STANDARD.encode(data)),
            pose,
            raster: [0.; 4],
            axis: [0.; 2],
            reflection: [0.; 2],
            clockwise: false,
            params: None,
        })
    }
}
pub(super) fn parse(s: &Station, fix: &str) -> Result<Vec<[f64; 4]>> {
    let encoded = s.scv10_rings.as_ref().ok_or("OPT SCV10 grid missing")?;
    let n = s.rows as usize;
    if !fix.is_empty()
        || !matches!(s.cols, 2083 | 8333)
        || n * s.cols as usize > 50_000_000
        || s.raster != [0.; 4]
        || s.axis != [0.; 2]
        || s.reflection != [0.; 2]
        || s.clockwise
        || s.params.is_some()
        || encoded.len() != 4 * (n * 32).div_ceil(3)
    {
        return Err("OPT SCV10 directory".into());
    }
    let raw = STANDARD.decode(encoded).map_err(|e| e.to_string())?;
    if raw.len() != 32 * n {
        return Err("OPT SCV10 angles".into());
    }
    raw.chunks_exact(32)
        .map(|r| {
            let v: [f64; 4] =
                std::array::from_fn(|i| f64::from_le_bytes(r[i * 8..][..8].try_into().unwrap()));
            let [a, span, da, dv] = v;
            let pi = std::f64::consts::PI;
            if !((0.0..=2. * pi).contains(&a)
                && (span - 5. * pi / 3.).abs() < 0.001
                && da.abs() < 1e-5
                && (dv * s.cols as f64 - span).abs() < 0.01)
            {
                return Err("OPT SCV10 angle out of bounds".into());
            }
            Ok(v)
        })
        .collect()
}
#[inline]
pub(super) fn ticks(word: u32) -> Result<u32> {
    let value = word % RADIX;
    if !(1..=2_700_000).contains(&value) || word / RADIX >= 13 * 13 * 9 {
        return Err("OPT invalid SCV10 measurement".into());
    }
    Ok(value)
}
#[inline]
fn base(ring: [f64; 4], column: u32, ticks: u32) -> Xyz {
    let [a, v, da, dv] = ring;
    let j = column as f64;
    let (sh, ch) = libm::sincos(a + da * j);
    let (s, c) = libm::sincos(j * dv + (v - 2.5 * std::f64::consts::PI));
    let r = ticks as f64 * 0.0001;
    [-sh * (r * s), -ch * (r * s), r * c]
}
#[inline]
pub(super) fn local(ring: [f64; 4], column: u32, word: u32) -> Result<Xyz> {
    let mut xyz = base(ring, column, ticks(word)?);
    let mut codes = word / RADIX;
    for (x, base) in xyz.iter_mut().zip([13, 13, 9]) {
        *x = f64::from_bits(
            x.to_bits()
                .wrapping_add_signed(unzig(codes % base) as i32 as i64),
        );
        if !x.is_finite() {
            return Err("OPT invalid SCV10 correction".into());
        }
        codes /= base;
    }
    Ok(xyz)
}

impl Models {
    // XY involves two trigonometric products, Z only one. Preserve every
    // bit change or reject the export before publication.
    pub(crate) fn scv10_tag(&self, b: &[u8; ROW], d: u32, xyz: Xyz) -> Result<u32> {
        let id = u16::from_le_bytes(b[28..30].try_into().unwrap());
        let row = u32::from_le_bytes(b[30..34].try_into().unwrap());
        let col = u32::from_le_bytes(b[34..38].try_into().unwrap());
        let s = self.get(id)?;
        if !(1..=2_700_000).contains(&d) || col >= s.s.cols {
            return Err("OPT invalid SCV10 address or ticks".into());
        }
        let ring = *s.rings.get(row as usize).ok_or("OPT invalid SCV10 row")?;
        let pred = base(ring, col, d);
        let mut code = 0;
        for j in (0..3).rev() {
            let delta = xyz[j].to_bits().wrapping_sub(pred[j].to_bits()) as i64;
            let limit = if j == 2 { 4 } else { 6 };
            if !xyz[j].is_finite() || !(-limit..=limit).contains(&delta) {
                return Err("OPT SCV10 local correction outside supported profile. Choose OPT 1.2 for the registered stream.".into());
            }
            code = code * 13 + zig(delta as u32);
        }
        Ok(d + code * RADIX)
    }
}
