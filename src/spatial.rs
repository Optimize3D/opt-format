//! Format-level, block-granular access to original coordinates and row identities.
use super::*;

/// Directory of independently addressable blocks. Opening reads only metadata.
/// Use [crate::verify] before trusting data from an unknown producer.
pub struct SpatialIndex(Reader);

#[derive(Debug)]
pub struct Leaf {
    pub stripe: usize,
    pub block: usize,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub count: usize,
    pub coarse: bool,
    pub surface_rows: Option<usize>,
}

#[derive(Debug)]
pub struct Point {
    pub output_row: u64,
    pub xyz: [f64; 3],
}
impl SpatialIndex {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self(Reader::open(path.as_ref())?))
    }

    pub fn count(&self) -> u64 {
        self.0.l.h.count
    }
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let mut b = Bounds::empty();
        for leaf in self.leaves() {
            b.add(leaf.min);
            b.add(leaf.max);
        }
        (b.lo, b.hi)
    }

    pub fn leaves(&self) -> impl Iterator<Item = Leaf> + '_ {
        self.0.index.stripes.iter().enumerate().flat_map(|(i, s)| {
            s.blocks.iter().enumerate().map(move |(j, b)| Leaf {
                stripe: i,
                block: j,
                min: b.bounds.lo,
                max: b.bounds.hi,
                count: b.n,
                coarse: j < s.coarse,
                surface_rows: b.display_rows,
            })
        })
    }

    /// Reads a single complete leaf, including all flags. Positions use the
    /// original coordinate system. For acquisition metadata use visit_registered.
    pub fn points(&self, stripe: usize, block: usize) -> Result<Vec<Point>> {
        let r = &self.0;
        let s = r.index.stripes.get(stripe).ok_or("stripe out of bounds")?;
        let b = s.blocks.get(block).ok_or("block out of bounds")?;
        let (rows, order, _) = r.read_block(b, None, s.first)?;
        if order.len() != b.n || rows.len() != b.n * r.l.stride {
            return Err("invalid decoded length".into());
        }
        let mut out = Vec::with_capacity(b.n);
        let mut prev = None;
        let mut bounds = Bounds::empty();
        for (row, j) in rows.chunks_exact(r.l.stride).zip(order) {
            if j >= s.n || prev.is_some_and(|v| j <= v) {
                return Err("invalid point order".into());
            }
            let xyz = r.l.position(row);
            if !b.bounds.contains(xyz) {
                return Err("invalid leaf coordinate".into());
            }
            bounds.add(xyz);
            out.push(Point {
                output_row: s.first + j as u64,
                xyz,
            });
            prev = Some(j);
        }
        if bounds != b.bounds {
            return Err("leaf bounds mismatch".into());
        }
        Ok(out)
    }
}
