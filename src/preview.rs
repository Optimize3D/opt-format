//! The thumbnail has no authority over picking or editing. Samples are
//! original positions in Morton order, quantized only for the provisional VAO.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
const CAP: u64 = 65_536;
#[derive(Default)]
pub(super) struct Samples {
    points: Vec<(Xyz, [u8; 3])>,
    extent: Option<Bounds>,
}
impl Samples {
    pub fn merge(&mut self, other: Self) {
        if let Some(b) = other.extent {
            let e = self.extent.get_or_insert(b);
            e.add(b.lo);
            e.add(b.hi);
        }
        self.points.extend(other.points);
    }
    pub fn collect(
        &mut self,
        l: &Layout,
        raw: &[u8],
        order: &[(u64, u32)],
        first: u64,
        bounds: Bounds,
    ) {
        let extent = self.extent.get_or_insert(bounds);
        extent.add(bounds.lo);
        extent.add(bounds.hi);
        let rgb = rgb_indices(&l.h);
        let stride = l.h.count.div_ceil(CAP);
        let mut k = (stride - first % stride) % stride;
        while k < order.len() as u64 {
            let row = part(raw, l.stride, order[k as usize].1);
            let color = rgb.map(|index| {
                index.map_or(190, |i| {
                    let ty = l.h.properties[i].kind;
                    rgb_byte(ty, number(ty, l.field(row, i))) as u8
                })
            });
            self.points.push((l.position(row), color));
            k += stride;
        }
    }
    pub fn packed(self) -> Option<String> {
        let b = self.extent?;
        if !b.valid() {
            return None;
        }
        let span = (0..3).map(|i| b.hi[i] - b.lo[i]).fold(1e-6, f64::max);
        let mut buf = Vec::with_capacity(self.points.len() * 9);
        for (p, c) in self.points {
            for (i, x) in p.iter().enumerate() {
                let t = ((*x - b.lo[i]) - (b.hi[i] - b.lo[i]) * 0.5) / (span * 0.5);
                buf.extend_from_slice(&((t.clamp(-1., 1.) * 32767.).round() as i16).to_le_bytes());
            }
            buf.extend(c);
        }
        Some(STANDARD.encode(buf))
    }
}
const RGB_NAMES: [[&str; 3]; 3] = [
    ["red", "r", "diffuse_red"],
    ["green", "g", "diffuse_green"],
    ["blue", "b", "diffuse_blue"],
];
pub(super) fn rgb_indices(h: &ply::Header) -> [Option<usize>; 3] {
    RGB_NAMES.map(|aliases| aliases.into_iter().find_map(|alias| h.property(alias)))
}
pub(super) fn rgb_byte(kind: ply::Scalar, value: f64) -> f64 {
    let value = match kind {
        ply::Scalar::F32 | ply::Scalar::F64 if (0.0..=1.0).contains(&value) => value * 255.0,
        ply::Scalar::U16 => value * (255.0 / 65535.0),
        _ => value,
    };
    value.round().clamp(0.0, 255.0)
}
