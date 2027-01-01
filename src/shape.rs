//! Lossless local surface prediction. A surface NEVER replaces a measured
//! point. Only the bitwise residual of one coordinate is stored. The other
//! two coordinates remain independent so no cycles or drift are possible.
use super::*;
use nalgebra::{DMatrix, DVector};
#[derive(Serialize, Deserialize, Debug)]
pub(super) enum Surface {
    Plane([f64; 3]),
    Curved([f64; 6]),
    Cylinder {
        along_first: bool,
        center: [f64; 2],
        radius2: f64,
        lower: bool,
    },
}
#[derive(Serialize, Deserialize, Debug)]
pub(super) struct Model {
    pub axis: usize,
    surface: Surface,
}
impl Model {
    pub fn name(&self) -> &'static str {
        match self.surface {
            Surface::Plane(_) => "plane",
            Surface::Curved(_) => "curved",
            Surface::Cylinder { .. } => "cylinder",
        }
    }
    fn predict(&self, p: Xyz, kind: ply::Scalar) -> u64 {
        let x = p[(self.axis + 1) % 3];
        let y = p[(self.axis + 2) % 3];
        let v = match self.surface {
            Surface::Plane([a, b, c]) => a + b * x + c * y,
            Surface::Curved([a, b, c, d, e, f]) => {
                a + b * x + c * y + d * x * x + e * x * y + f * y * y
            }
            Surface::Cylinder {
                along_first,
                center: [u, v],
                radius2,
                lower,
            } => {
                let d = (if along_first { y } else { x }) - u;
                let side = (radius2 - d * d).max(0.).sqrt();
                if lower { v - side } else { v + side }
            }
        };
        if !v.is_finite() {
            return 0;
        }
        if matches!(kind, ply::Scalar::F32) {
            (v as f32).to_bits() as u64
        } else {
            v.to_bits()
        }
    }
    pub fn apply(&self, l: &Layout, data: &mut [u8]) {
        let j = l.xyz[self.axis];
        let ty = l.h.properties[j].kind;
        let at = l.offsets[j];
        let width = ty.width();
        for row in data.chunks_exact_mut(l.stride) {
            let v = l.field(row, j) ^ self.predict(l.position(row), ty);
            row[at..at + width].copy_from_slice(&v.to_le_bytes()[..width]);
        }
    }
}
fn fit(points: &[Xyz], mode: usize) -> Option<Surface> {
    // Fit only a bounded sub-sample. Degenerate and ill-conditioned fits
    // can be discarded since every candidate competes against raw coding.
    let n = if mode == 1 { 6 } else { 3 };
    let mut a = DMatrix::<f64>::zeros(n, n);
    let mut b = DVector::<f64>::zeros(n);
    for &[x, y, z] in points {
        let t = if mode == 2 { y } else { x };
        let (v, r) = if mode < 2 {
            ([1., x, y, x * x, x * y, y * y], z)
        } else {
            ([1., 2. * t, 2. * z, 0., 0., 0.], t * t + z * z)
        };
        for i in 0..n {
            b[i] += v[i] * r;
            for j in 0..n {
                a[(i, j)] += v[i] * v[j]
            }
        }
    }
    let c = a.lu().solve(&b)?;
    if !c.iter().all(|x| x.is_finite()) {
        return None;
    }
    Some(match mode {
        0 => Surface::Plane([c[0], c[1], c[2]]),
        1 => Surface::Curved(std::array::from_fn(|i| c[i])),
        _ => {
            let r = c[0] + c[1] * c[1] + c[2] * c[2];
            if r <= 0. || !r.is_finite() {
                return None;
            }
            Surface::Cylinder {
                along_first: mode == 2,
                center: [c[1], c[2]],
                radius2: r,
                lower: points.iter().filter(|p| p[2] < c[2]).count() > points.len() / 2,
            }
        }
    })
}
pub(super) fn choose(
    l: &Layout,
    data: &[u8],
    order: &[(u64, u32)],
    cols: &[Column],
    enc: &mut zstd::bulk::Compressor<'_>,
) -> Result<Option<(Model, Column, Vec<u8>)>> {
    if order.len() < 1024 || l.xyz.iter().any(|&i| cols[i + 1].derived()) {
        return Ok(None);
    }
    let sample: Vec<_> = order
        .iter()
        .step_by(order.len().div_ceil(384))
        .map(|&(_, j)| l.position(part(data, l.stride, j)))
        .collect();
    let mut best = None;
    let mut gain = 0.;
    for (axis, &j) in l.xyz.iter().enumerate() {
        let kind = l.h.properties[j].kind;
        if !matches!(kind, ply::Scalar::F32 | ply::Scalar::F64) || cols[j + 1].bytes < 256 {
            continue;
        }
        let pts: Vec<_> = sample
            .iter()
            .map(|p| [p[(axis + 1) % 3], p[(axis + 2) % 3], p[axis]])
            .collect();
        for m in 0..4 {
            let Some(surface) = fit(&pts, m) else {
                continue;
            };
            let model = Model { axis, surface };
            let cost = sample
                .iter()
                .map(|&p| {
                    let bits = if kind.width() == 4 {
                        (p[axis] as f32).to_bits() as u64
                    } else {
                        p[axis].to_bits()
                    };
                    (64 - (bits ^ model.predict(p, kind)).leading_zeros()) as f64
                })
                .sum::<f64>()
                / sample.len() as f64;
            let saving = cols[j + 1].bytes as f64 - cost * order.len() as f64 / 8.;
            if saving > gain {
                gain = saving;
                best = Some(model)
            }
        }
    }
    if let Some(model) = best {
        let i = l.xyz[model.axis];
        let ty = l.h.properties[i].kind;
        let residual: Vec<_> = order
            .iter()
            .map(|&(_, j)| {
                let row = part(data, l.stride, j);
                l.field(row, i) ^ model.predict(l.position(row), ty)
            })
            .collect();
        let (col, packed) = column::pack(&residual, ty.width(), false, enc)?;
        let overhead = serde_json::to_vec(&model).map_err(|e| e.to_string())?.len() + 48;
        if packed.len() + overhead < (cols[i + 1].bytes as usize) {
            return Ok(Some((model, col, packed)));
        }
    }
    Ok(None)
}
