//! Format-level, block-granular access to original coordinates and row identities.
use super::*;

/// An immutable byte-addressable OPT archive. Implementations must return
/// exactly the requested bytes or an error, including for concurrent reads.
/// For HTTP, pin a strong ETag or immutable object version, require a matching
/// Content-Range and length, and reject changed objects or non-206 responses.
/// The codec does not fetch URLs by itself.
pub trait RangeSource: Send + Sync {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn read_exact_at(&self, offset: u64, dst: &mut [u8]) -> Result<()>;
}

pub(super) struct LocalSource {
    pub file: File,
    pub bytes: u64,
}
impl RangeSource for LocalSource {
    fn len(&self) -> u64 {
        self.bytes
    }
    fn read_exact_at(&self, offset: u64, dst: &mut [u8]) -> Result<()> {
        if offset
            .checked_add(dst.len() as u64)
            .is_none_or(|end| end > self.bytes)
        {
            return Err("OPT range outside archive".into());
        }
        read_at(&self.file, offset, dst)
    }
}

/// Directory of independently addressable blocks. Opening reads only metadata.
/// Use [Self::verify] before trusting data from an unknown producer.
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

/// Exact retained observation from one registered leaf. Resolve station_id
/// against stations() for job, UID, source key, calibration and pose.
#[derive(Debug, Clone, Copy)]
pub struct RegisteredLeafPoint {
    pub station_id: u16,
    pub measurement: RegisteredReturn,
}
impl SpatialIndex {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self(Reader::open(path.as_ref())?))
    }

    /// Open an immutable byte source using only the signature, footer and index.
    /// Subsequent leaf reads do not require the rest of the compressed payload.
    pub fn open_source(source: impl RangeSource + 'static) -> Result<Self> {
        Ok(Self(Reader::open_source(Box::new(source))?))
    }

    pub fn count(&self) -> u64 {
        self.0.l.h.count
    }

    /// The station directory is empty for scalar profiles.
    pub fn stations(&self) -> &[RayStation] {
        &self.0.index.rays
    }

    /// Full logical and per-stripe integrity check of the selected archive.
    /// This is not authentication; compare a trusted physical digest separately.
    pub fn verify(&self) -> Result<String> {
        self.0.restore(std::io::sink(), api::workers())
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

    fn block(&self, stripe: usize, block: usize) -> Result<(&Stripe, &Block)> {
        let s = self
            .0
            .index
            .stripes
            .get(stripe)
            .ok_or("stripe out of bounds")?;
        let b = s.blocks.get(block).ok_or("block out of bounds")?;
        Ok((s, b))
    }

    /// Read one leaf's positions and original output rows, in stored order.
    /// Scalar profiles may use a non-monotonic Morton permutation; it is
    /// validated for range and uniqueness, not incorrectly required to be sorted.
    /// Registered profiles retain their stricter increasing row-map contract.
    pub fn points(&self, stripe: usize, block: usize) -> Result<Vec<Point>> {
        let r = &self.0;
        let (s, b) = self.block(stripe, block)?;
        let (rows, order, _) = r.read_block(b, None, s.first)?;
        if order.len() != b.n || rows.len() != b.n * r.l.stride {
            return Err("invalid decoded length".into());
        }
        let registered = r.models.is_some();
        let mut seen = if registered { vec![] } else { vec![false; s.n] };
        let mut out = Vec::with_capacity(b.n);
        let mut prev = None;
        let mut bounds = Bounds::empty();
        for (row, j) in rows.chunks_exact(r.l.stride).zip(order) {
            if j >= s.n
                || if registered {
                    prev.is_some_and(|v| j <= v)
                } else {
                    std::mem::replace(&mut seen[j], true)
                }
            {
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

    /// Read one registered leaf with RGBI, flags, original addresses, native
    /// range and both coordinate systems. No whole-cloud conversion or scan
    /// through other blocks is required. Validates the selected payload and
    /// bounds only; call verify or visit_registered for a complete audit.
    pub fn registered_points(
        &self,
        stripe: usize,
        block: usize,
    ) -> Result<Vec<RegisteredLeafPoint>> {
        let r = &self.0;
        let (s, b) = self.block(stripe, block)?;
        let models = r
            .models
            .as_ref()
            .ok_or("OPT 1.3 registered source required")?;
        let mut stations = [None; 257];
        for station in &r.index.rays {
            stations[station.id as usize] = Some(station);
        }
        let mut out = Vec::with_capacity(b.n);
        let mut prev = None;
        let mut bounds = Bounds::empty();
        r.rays(
            b,
            |j, xyz, rgb_intensity, station_id, row, column, flags, tag| {
                if j >= s.n || prev.is_some_and(|v| j <= v) || !b.bounds.contains(xyz) {
                    return Err("invalid registered leaf row".into());
                }
                let station = stations
                    .get(station_id as usize)
                    .and_then(|s| *s)
                    .ok_or("OPT missing station")?;
                let point_id = row
                    .checked_mul(station.cols)
                    .and_then(|v| v.checked_add(column))
                    .ok_or("OPT source address overflow")?;
                let (scanner_xyz, range_ticks) =
                    models.measurement(station_id, row, column, tag as u32)?;
                let range = range_ticks.map_or_else(
                    || f32::from_bits((tag as u32) & 0x7fffffff),
                    |v| (v as f64 * 0.0001) as f32,
                );
                bounds.add(xyz);
                out.push(RegisteredLeafPoint {
                    station_id,
                    measurement: RegisteredReturn {
                        output_row: s.first + j as u64,
                        point_id,
                        valid_ordinal: (tag >> 32) as u32,
                        row,
                        column,
                        before_turn: range_ticks.is_none() && tag as u32 >> 31 != 0,
                        range,
                        range_ticks,
                        scanner_xyz,
                        xyz,
                        rgb_intensity,
                        flags,
                    },
                });
                prev = Some(j);
                Ok(())
            },
        )?;
        if out.len() != b.n || bounds != b.bounds {
            return Err("registered leaf bounds or count mismatch".into());
        }
        Ok(out)
    }
}
