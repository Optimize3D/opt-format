//! Propose dependencies, then require bit equality for every row in each leaf.
//! A name, scanner pose, or global row alone is never sufficient evidence.
use super::*;
#[derive(Serialize, Deserialize, Clone)]
pub(super) enum Rule {
    Row,
    Copy(usize),
    Affine {
        src: [usize; 3],
        scale: Option<Xyz>,
        weights: Xyz,
        offset: f64,
    },
}
impl Rule {
    pub fn needs(&self) -> &[usize] {
        match self {
            Self::Row => &[],
            Self::Copy(i) => std::slice::from_ref(i),
            Self::Affine { src, .. } => src,
        }
    }
    pub fn eval(&self, l: &Layout, row: &[u8], ordinal: u64) -> u64 {
        match self {
            Self::Row => ordinal as u32 as u64,
            Self::Copy(k) => l.field(row, *k),
            Self::Affine {
                src,
                scale,
                weights: w,
                offset,
            } => {
                let p: Xyz = std::array::from_fn(|a| {
                    let bits = l.field(row, src[a]) as u32;
                    if let Some(scale) = scale {
                        bits as i32 as f64 * scale[a]
                    } else {
                        f32::from_bits(bits) as f64
                    }
                });
                (p[0] * w[0] + p[1] * w[1] + p[2] * w[2] + offset).to_bits()
            }
        }
    }
}
pub(super) fn propose(l: &Layout, _header: &str) -> Vec<Option<Rule>> {
    let h = &l.h;
    let mut rules = vec![None; h.properties.len()];
    for key in ["source_index", "source_index_low", "edit_address_low"] {
        if let Some(i) = h.property(key)
            && l.width(i + 1) == 4
        {
            rules[i] = Some(Rule::Row)
        }
    }
    rules
}
