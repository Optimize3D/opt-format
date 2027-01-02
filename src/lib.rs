//! OPT 1.0 through 1.3: an immutable scalar point stream with independently accessible
//! columns. Bound each permutation to a stripe so restoring source order
//! requires neither a full-file sort nor a random-write backing file.
#[cfg(not(target_pointer_width = "64"))]
compile_error!("OPT requires a 64-bit target");
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
};

mod pipeline;
mod ply;
mod publish;
pub type Result<T> = std::result::Result<T, String>;
fn io(e: std::io::Error) -> String {
    e.to_string()
}
use serde::{Deserialize, Serialize};
use std::{
    io::{Seek, SeekFrom},
    thread,
    time::Instant,
};
mod column;
mod palette;
const FAST_MAGIC: &[u8; 8] = b"OPTC\x01\x02\r\n";

mod bootstrap;
mod scan;
const PATCH_MAGIC: &[u8; 8] = b"OPTC\x01\x01\r\n";
mod preview;
mod ray;

pub use ray::Station as RayStation;

type RayFrames = std::sync::mpsc::Receiver<(Vec<u8>, Vec<u64>)>;
type RayInput = ((Vec<RayStation>, Vec<String>), RayFrames);
mod spatial;
pub use spatial::{Leaf, Point, RangeSource, RegisteredLeafPoint, SpatialIndex};
mod redundancy;
mod shape;
use column::{Column, word};
use redundancy::Rule;
const MAGIC: &[u8; 8] = b"OPTC\x01\x00\r\n";
const FOOT: u64 = 48;
const HEADER_LIMIT: usize = 4 << 20;
const INDEX_LIMIT: usize = 128 << 20;
const STRIPE_BYTES: usize = 96 << 20;
const MAX_ROWS: usize = 1 << 20;
const MAX_LEAF: usize = 65536;
type Xyz = [f64; 3];
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
struct Bounds {
    #[cfg_attr(not(feature = "roundtrip"), serde(deserialize_with = "ray::array"))]
    lo: Xyz,
    #[cfg_attr(not(feature = "roundtrip"), serde(deserialize_with = "ray::array"))]
    hi: Xyz,
}
impl Bounds {
    fn empty() -> Self {
        Self {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
        }
    }
    fn add(&mut self, p: Xyz) {
        for (i, x) in p.into_iter().enumerate() {
            self.lo[i] = self.lo[i].min(x);
            self.hi[i] = self.hi[i].max(x);
        }
    }
    fn valid(&self) -> bool {
        (0..3).all(|a| {
            self.lo[a].is_finite()
                && self.hi[a].is_finite()
                && (self.hi[a] - self.lo[a]).is_finite()
                && self.lo[a] <= self.hi[a]
        })
    }
    fn contains(&self, p: Xyz) -> bool {
        (0..3).all(|a| self.lo[a] <= p[a] && p[a] <= self.hi[a])
    }
    fn intersects(&self, o: &Self) -> bool {
        (0..3).all(|a| self.lo[a] <= o.hi[a] && o.lo[a] <= self.hi[a])
    }
}
#[derive(Serialize, Deserialize, Debug)]
struct Patch {
    offset: u64,
    column: Column,
}
#[derive(Serialize, Deserialize, Debug)]
struct Block {
    // A verified surface population lets readers skip empty blocks and
    // distinguish a surface-only file without a full source scan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_rows: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    patch: Option<Patch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<shape::Model>,
    offset: u64,
    n: usize,
    bounds: Bounds,
    columns: Vec<Column>,
}
#[derive(Serialize, Deserialize, Debug)]
struct Stripe {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ray_proof: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proof: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    coarse: usize,
    #[serde(default)]
    groups: Vec<Bounds>,
    first: u64,
    n: usize,
    blocks: Vec<Block>,
}
#[derive(Serialize, Deserialize)]
struct Index {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rays: Vec<RayStation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    axis_corrections: Vec<String>,
    // Optional SHA-256 states *before* each stripe. Never treated as proof.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    continuations: Vec<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stripe_root: Option<String>,
    #[serde(default)]
    preview: Option<String>,
    rules: Vec<Option<Rule>>,
    header: String,
    sha256: String,
    stripes: Vec<Stripe>,
}
fn is_zero(x: &usize) -> bool {
    *x == 0
}
impl Index {
    fn root(&self) -> Result<String> {
        let mut h = Sha256::new();
        // Stable hash domain required to verify archived OPT stripes.
        h.update(b"suite.opt.stripes.v1");
        h.update(Sha256::digest(self.header.as_bytes()));
        for s in &self.stripes {
            h.update(s.first.to_le_bytes());
            h.update((s.n as u64).to_le_bytes());
            h.update(
                s.proof
                    .as_ref()
                    .ok_or("OPT missing stripe digest")?
                    .as_bytes(),
            );
        }
        Ok(hex(h.finalize()))
    }
}
struct Layout {
    h: ply::Header,
    offsets: Vec<usize>,
    xyz: [usize; 3],
    stride: usize,
}
fn layout(bytes: &[u8]) -> Result<Layout> {
    let h = ply::Header::parse(bytes)?;
    let xyz = [
        h.property("x").ok_or("missing x")?,
        h.property("y").ok_or("missing y")?,
        h.property("z").ok_or("missing z")?,
    ];
    ply::Identity::resolve(&h)?;
    ply::label_index(&h)?;
    let mut stride = 0usize;
    let offsets = h
        .properties
        .iter()
        .map(|p| {
            let pos = stride;
            stride += p.kind.width();
            pos
        })
        .collect();
    if stride > 1024 {
        return Err("row too wide".into());
    }
    Ok(Layout {
        h,
        offsets,
        xyz,
        stride,
    })
}
fn number(kind: ply::Scalar, v: u64) -> f64 {
    use ply::Scalar::*;
    match kind {
        F32 => f32::from_bits(v as u32) as f64,
        F64 => f64::from_bits(v),
        I8 => v as i8 as f64,
        I16 => v as i16 as f64,
        I32 => v as i32 as f64,
        _ => v as f64,
    }
}
impl Layout {
    fn width(&self, i: usize) -> usize {
        if i == 0 {
            4
        } else {
            self.h.properties[i - 1].kind.width()
        }
    }
    fn field(&self, b: &[u8], i: usize) -> u64 {
        let x = self.offsets[i];
        word(&b[x..x + self.width(i + 1)])
    }
    fn position(&self, b: &[u8]) -> Xyz {
        self.xyz
            .map(|i| number(self.h.properties[i].kind, self.field(b, i)))
    }
    fn size(&self, head: usize) -> Result<u64> {
        self.h
            .count
            .checked_mul(self.stride as u64)
            .and_then(|n| n.checked_add(head as u64))
            .ok_or("OPT size overflow".into())
    }
}
fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}
fn key(p: [f64; 3], min: [f64; 3], max: [f64; 3]) -> Result<u64> {
    let mut grid = [0u64; 3];
    for a in 0..3 {
        if !p[a].is_finite() || p[a] < min[a] || p[a] > max[a] {
            return Err("Point outside verified cache bounds".into());
        }
        grid[a] = if max[a] > min[a] {
            (((p[a] - min[a]) / (max[a] - min[a])) * 2_097_151.)
                .round()
                .clamp(0., 2_097_151.) as u64
        } else {
            0
        };
    }
    Ok(spread21(grid[0]) | (spread21(grid[1]) << 1) | (spread21(grid[2]) << 2))
}
fn spread21(mut n: u64) -> u64 {
    n &= 0x1fffff;
    n = (n | (n << 32)) & 0x1f00000000ffff;
    n = (n | (n << 16)) & 0x1f0000ff0000ff;
    n = (n | (n << 8)) & 0x100f00f00f00f00f;
    n = (n | (n << 4)) & 0x10c30c30c30c30c3;
    (n | (n << 2)) & 0x1249249249249249
}
fn part(data: &[u8], stride: usize, row: u32) -> &[u8] {
    let at = stride * row as usize;
    &data[at..at + stride]
}
fn pack_block(
    l: &Layout,
    data: &[u8],
    order: &[(u64, u32)],
    first: u64,
    rules: &[Option<Rule>],
    shapes: bool,
) -> Result<(Block, Vec<u8>)> {
    let mut bounds = Bounds::empty();
    let mut cols = Vec::new();
    let mut payload = Vec::new();
    let mut enc = zstd::bulk::Compressor::new(1).map_err(io)?;
    let mut values = Vec::with_capacity(order.len());
    for &(_, row) in order {
        bounds.add(l.position(part(data, l.stride, row)));
        values.push(row as u64);
    }
    let (map, b) = column::pack(&values, 4, false, &mut enc)?;
    cols.push(map);
    payload.extend(b);
    let normals = palette::candidate(rules);
    let mut skip = 0;
    for (i, p) in l.h.properties.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            cols.push(Column {
                bytes: 0,
                crc: 0,
                mode: 7,
            });
            continue;
        }
        if Some(i) == normals
            && let Some(b) = palette::pack(l, data, order, i, &mut enc)?
        {
            cols.push(Column {
                bytes: b.len() as u32,
                crc: crc32c::crc32c(&b),
                mode: 6,
            });
            payload.extend(b);
            skip = 2;
            continue;
        }
        if let Some(rule) = &rules[i]
            && order.iter().all(|&(_, j)| {
                let row = part(data, l.stride, j);
                rule.eval(l, row, first + j as u64) == l.field(row, i)
            })
        {
            cols.push(Column::reference());
            continue;
        }
        values.clear();
        for &(_, row) in order {
            values.push(l.field(part(data, l.stride, row), i))
        }
        let (col, b) = column::pack(
            &values,
            p.kind.width(),
            matches!(p.kind, ply::Scalar::F32 | ply::Scalar::F64),
            &mut enc,
        )?;
        cols.push(col);
        payload.extend(b);
    }
    let mut model = None;
    if shapes && let Some((m, col, compressed)) = shape::choose(l, data, order, &cols, &mut enc)? {
        let i = l.xyz[m.axis] + 1;
        let start = cols[..i].iter().map(|c| c.bytes as usize).sum::<usize>();
        payload.splice(start..start + cols[i].bytes as usize, compressed);
        cols[i] = col;
        model = Some(m);
    }
    Ok((
        Block {
            display_rows: None,
            model,
            patch: None,
            offset: 0,
            n: order.len(),
            bounds,
            columns: cols,
        },
        payload,
    ))
}
fn regular(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path).map_err(io)?;
    if !m.is_file() {
        return Err("OPT requires a regular file".into());
    }
    Ok(m)
}
fn fresh(p: &Path) -> Result<File> {
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(p)
        .map_err(io)
}
fn encode_file(src: &Path, dst: &Path, threads: usize) -> Result<Value> {
    let size = regular(src)?.len();
    let file = File::open(src).map_err(io)?;
    let receipt = encode_rows(
        BufReader::with_capacity(1 << 20, file),
        size,
        dst,
        threads,
        None,
    )?;
    if regular(src)?.len() != size {
        return Err("OPT source changed".into());
    }
    Ok(receipt)
}

// A streaming encoder knows the exact byte count before projecting the
// first point. The file and streaming entry points must use the same layout.
fn encode_rows(
    mut input: impl BufRead + Send,
    bytes: u64,
    dst: &Path,
    threads: usize,
    source: Option<RayInput>,
) -> Result<Value> {
    let clock = Instant::now();
    let mut head = Vec::new();
    loop {
        let n = (&mut input)
            .take((HEADER_LIMIT + 1 - head.len()) as u64)
            .read_until(b'\n', &mut head)
            .map_err(io)?;
        if n == 0 || head.len() > HEADER_LIMIT {
            return Err("OPT bad source header".into());
        }
        if head.ends_with(b"\nend_header\n") || head.ends_with(b"\nend_header\r\n") {
            break;
        }
    }
    let l = layout(&head)?;
    if l.size(head.len())? != bytes {
        return Err("OPT requires exactly the declared scalar rows, without trailing data".into());
    }

    let mut hash = Sha256::new();
    hash.update(&head);
    let header = String::from_utf8(head).map_err(|_| "OPT invalid UTF-8 header")?;

    let (directory, tags) = source.unzip();
    let (rays, axis_corrections) = directory.unzip();
    let compact = rays.is_some();
    let magic = if compact { ray::MAGIC } else { FAST_MAGIC };
    let mut idx = Index {
        axis_corrections: axis_corrections.unwrap_or_default(),
        rays: rays.unwrap_or_default(),
        continuations: vec![],
        stripe_root: None,
        preview: None,
        rules: if compact {
            vec![None; l.h.properties.len()]
        } else {
            redundancy::propose(&l, &header)
        },
        header,
        sha256: String::new(),
        stripes: vec![],
    };
    let mut w = BufWriter::with_capacity(1 << 20, fresh(dst)?);
    w.write_all(magic).map_err(io)?;
    let (offset, blocks) =
        pipeline::compress(&l, &mut input, &mut w, &mut hash, &mut idx, threads, tags)?;

    idx.sha256 = hash
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if input.read(&mut [0u8; 1]).map_err(io)? != 0 {
        return Err("OPT unexpected trailing source data".into());
    }
    let index = serde_json::to_vec(&idx).map_err(|e| e.to_string())?;
    if index.len() > INDEX_LIMIT {
        return Err("OPT index too large".into());
    }
    w.write_all(&index).map_err(io)?;
    w.write_all(&Sha256::digest(&index)).map_err(io)?;
    w.write_all(&(index.len() as u64).to_le_bytes())
        .map_err(io)?;
    w.write_all(magic).map_err(io)?;
    w.flush().map_err(io)?;
    w.get_ref().sync_all().map_err(io)?;
    Ok(
        json!({"version":format!("1.{}",magic[5]),"pointCount":l.h.count,"originalBytes":bytes,"logicalSha256":idx.sha256,
        "byteLength":offset+index.len() as u64+FOOT,"blocks":blocks,"workers":threads,"seconds":clock.elapsed().as_secs_f64()}),
    )
}

use std::io::BufRead;
fn group_bounds(blocks: &[Block]) -> Vec<Bounds> {
    blocks
        .chunks(8)
        .map(|batch| {
            let mut parent = Bounds::empty();
            for block in batch {
                parent.add(block.bounds.lo);
                parent.add(block.bounds.hi);
            }
            parent
        })
        .collect()
}
struct Reader {
    models: Option<ray::Models>,
    version: u8,
    source: Box<dyn RangeSource>,
    index: Index,
    l: Layout,
    bytes: u64,
}
impl Reader {
    fn open(src: &Path) -> Result<Self> {
        let bytes = regular(src)?.len();
        Self::open_source(Box::new(spatial::LocalSource {
            file: File::open(src).map_err(io)?,
            bytes,
        }))
    }
    fn open_source(source: Box<dyn RangeSource>) -> Result<Self> {
        let bytes = source.len();
        if bytes < FOOT + 8 {
            return Err("unsupported OPT magic or version".into());
        }
        let mut prefix = [0; 8];
        source.read_exact_at(0, &mut prefix)?;
        let compact = &prefix == ray::MAGIC;
        if bytes < FOOT + 8
            || (!compact && &prefix != MAGIC && &prefix != PATCH_MAGIC && &prefix != FAST_MAGIC)
        {
            return Err("unsupported OPT magic or version".into());
        }
        let mut foot = [0; 48];
        source.read_exact_at(bytes - FOOT, &mut foot)?;
        let len = word(&foot[32..40]);
        if foot[40..] != prefix || len > INDEX_LIMIT as u64 || len > bytes - FOOT - 8 {
            return Err("OPT invalid footer".into());
        }
        let end = bytes - FOOT - len;
        let mut data = vec![0; len as usize];
        source.read_exact_at(end, &mut data)?;
        if Sha256::digest(&data)[..] != foot[..32] {
            return Err("OPT index digest mismatch".into());
        }
        let mut index: Index = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        if !index.continuations.is_empty()
            && (prefix != *FAST_MAGIC
                || index.stripe_root.is_some()
                || index.continuations.len() != index.stripes.len()
                || index.continuations.iter().any(|state| state.len() != 104))
        {
            return Err("Invalid OPT continuation directory".into());
        }
        if index.header.len() > HEADER_LIMIT
            || match &index.stripe_root {
                None => index.sha256.len() != 64,
                Some(root) => {
                    &prefix != FAST_MAGIC || !index.sha256.is_empty() || *root != index.root()?
                }
            }
        {
            return Err("OPT invalid header".into());
        }
        let l = layout(index.header.as_bytes())?;
        let models = if compact {
            if index.rules.iter().any(Option::is_some) || index.preview.is_some() {
                return Err("Unexpected OPT ray dependency".into());
            }
            Some(ray::Models::new(&l, &index.rays, &index.axis_corrections)?)
        } else {
            if !index.rays.is_empty() || !index.axis_corrections.is_empty() {
                return Err("Unexpected OPT ray directory".into());
            }
            None
        };
        if index.rules.len() != l.h.properties.len()
            || index.rules.iter().flatten().any(|r| {
                r.needs()
                    .iter()
                    .any(|&k| k >= index.rules.len() || index.rules[k].is_some())
            })
        {
            return Err("OPT invalid predictor dependency".into());
        }
        let mut rows = 0u64;
        let mut offset = 8u64;
        for s in &mut index.stripes {
            if compact != s.ray_proof.is_some()
                || s.ray_proof
                    .as_ref()
                    .is_some_and(|v| v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err("OPT invalid source proof".into());
            }
            if s.first != rows || s.n == 0 || s.n > MAX_ROWS || s.n * l.stride > STRIPE_BYTES {
                return Err("OPT invalid stripe".into());
            }
            let mut count = 0;
            for b in &s.blocks {
                if b.offset != offset
                    || !b.bounds.valid()
                    || !(1..=MAX_LEAF).contains(&b.n)
                    || b.display_rows.is_some_and(|n| !compact || n > b.n)
                    || (!compact && b.columns.len() != l.h.properties.len() + 1)
                {
                    return Err("OPT invalid spatial block".into());
                }
                if compact {
                    if !ray::valid(b, models.as_ref().ok_or("OPT missing ray model")?)
                        || s.proof.is_none()
                    {
                        return Err("OPT invalid ray block".into());
                    }
                    offset += b.columns[0].bytes as u64;
                    count += b.n;
                    continue;
                }
                if let Some(m) = &b.model
                    && (m.axis > 2
                        || l.xyz.iter().any(|&i| b.columns[i + 1].derived())
                        || !matches!(
                            l.h.properties[l.xyz[m.axis]].kind,
                            ply::Scalar::F32 | ply::Scalar::F64
                        ))
                {
                    return Err("OPT invalid surface dependency".into());
                }
                let mut tail = 0;
                for (i, c) in b.columns.iter().enumerate() {
                    if (tail > 0) != (c.mode == 7) {
                        return Err("Invalid OPT vector extent".into());
                    }
                    if c.mode == 6 {
                        if &prefix != FAST_MAGIC
                            || i == 0
                            || i + 2 >= b.columns.len()
                            || palette::candidate(&index.rules) != Some(i - 1)
                            || (i..i + 3).any(|j| {
                                l.width(j) != 4
                                    || !l.h.properties[j - 1].name.starts_with("e57_raw_")
                            })
                        {
                            return Err("Invalid OPT vector columns".into());
                        }
                        tail = 2;
                    } else if tail > 0 {
                        tail -= 1;
                    }
                    if (c.derived() && (i == 0 || index.rules[i - 1].is_none()))
                        || !c.valid(b.n, l.width(i))
                    {
                        return Err("OPT invalid column".into());
                    }
                    offset += c.bytes as u64;
                }
                count += b.n;
            }
            if s.coarse > s.blocks.len()
                || (s.coarse > 0
                    && ((!compact && &prefix != FAST_MAGIC)
                        || s.blocks[..s.coarse].iter().map(|b| b.n).sum::<usize>()
                            != (s.n + 3) / 8))
                || s.proof
                    .as_ref()
                    .is_some_and(|v| v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err("Invalid OPT level or proof".into());
            }
            if count != s.n {
                return Err("OPT inconsistent block count".into());
            }
            let groups = group_bounds(&s.blocks);
            if s.groups.is_empty() {
                s.groups = groups;
            } else if s.groups != groups {
                return Err("OPT parent bounds mismatch".into());
            }
            rows += s.n as u64;
        }
        let label = if &prefix != MAGIC {
            ply::label_index(&l.h)?
        } else {
            None
        };
        for b in index.stripes.iter().flat_map(|s| &s.blocks) {
            if let Some(p) = &b.patch {
                if &prefix == MAGIC
                    || !label.is_some_and(|k| {
                        matches!(l.h.properties[k].kind, ply::Scalar::I32)
                            && !b.columns[k + 1].derived()
                    })
                    || p.offset != offset
                    || p.column.mode >= 5
                    || !p.column.valid(b.n, 4)
                    || index
                        .rules
                        .iter()
                        .flatten()
                        .any(|r| r.needs().contains(&label.unwrap()))
                {
                    return Err("Invalid OPT label update".into());
                }
                offset += p.column.bytes as u64;
            }
        }
        if rows != l.h.count || offset != end {
            return Err("OPT index extent mismatch".into());
        }
        l.size(index.header.len())?;
        if index.stripe_root.is_none() && !index.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("bad SHA-256".into());
        }
        if !index.continuations.is_empty()
            && (!bootstrap::scan_layout(&l) || index.stripes.iter().any(|s| s.proof.is_none()))
        {
            return Err("unexpected checkpoint layout".into());
        }
        if let Some(p) = &index.preview {
            use base64::{Engine, engine::general_purpose::STANDARD};
            if p.len() > 65536 * 12 {
                return Err("preview too large".into());
            }
            let n = STANDARD.decode(p).map_err(|e| e.to_string())?.len();
            if n == 0 || n % 9 != 0 || n as u64 / 9 > l.h.count {
                return Err("invalid preview".into());
            }
        }
        Ok(Self {
            models,
            version: prefix[5],
            source,
            index,
            l,
            bytes,
        })
    }
    fn summary(&self) -> Value {
        let mut extent = Bounds::empty();
        let mut models = std::collections::BTreeMap::new();
        let mut blocks = 0;
        let mut updates = 0;
        let mut patch_bytes = 0u64;
        let mut sizes = vec![0u64; self.l.h.properties.len() + 1];
        for b in self.index.stripes.iter().flat_map(|s| &s.blocks) {
            if let Some(m) = &b.model {
                *models.entry(m.name()).or_insert(0u32) += 1;
            }
            if let Some(p) = &b.patch {
                updates += 1;
                patch_bytes += p.column.bytes as u64;
            }
            blocks += 1;
            extent.add(b.bounds.lo);
            extent.add(b.bounds.hi);
            for (a, c) in sizes.iter_mut().zip(&b.columns) {
                *a += c.bytes as u64;
            }
        }
        json!({"version":format!("1.{}",self.version),"verification":"index only","pointCount":self.l.h.count,"byteLength":self.bytes,"bounds":extent,
        "logicalSha256":self.index.stripe_root.is_none().then_some(&self.index.sha256),"stripeRoot":self.index.stripe_root,"blocks":blocks,"preview":self.index.preview.is_some(),"surfaceBlocks":models,"labelPatchBlocks":updates,"labelPatchBytes":patch_bytes,"rowMapBytes":if self.models.is_some(){0}else{sizes[0]},
        "rayFrameBytes":if self.models.is_some(){sizes[0]}else{0},
        "displayRows":self.display_rows(),"rayStations":self.index.rays.len(),
        "rayMode":self.models.as_ref().map(ray::Models::mode),
        "rowMapStorage":if self.models.is_some(){"ray-frame"}else{"column"},
        "lodIndex":{"stripes":self.index.stripes.len(),"blocks":blocks,
            "coarseBlocks":self.index.stripes.iter().map(|s|s.coarse).sum::<usize>(),
            "coarseRows":self.index.stripes.iter().flat_map(|s|&s.blocks[..s.coarse]).map(|b|b.n as u64).sum::<u64>()},
        "properties":self.l.h.properties.iter().zip(&sizes[1..]).map(|(p,n)|json!({"name":p.name,"bytes":n})).collect::<Vec<_>>()})
    }
    fn read_stripe(&self, s: &Stripe) -> Result<Vec<u8>> {
        if self.models.is_some() {
            return self.ray_stripe(s);
        }
        let mut raw = vec![0; s.n * self.l.stride];
        let mut seen = vec![false; s.n];
        for b in &s.blocks {
            let (rows, map, _) = self.read_block(b, None, s.first)?;
            let mut check = Bounds::empty();
            for (row, j) in rows.chunks_exact(self.l.stride).zip(map) {
                if j >= s.n || std::mem::replace(&mut seen[j], true) {
                    return Err("invalid or duplicate row".into());
                }
                let p = self.l.position(row);
                if !b.bounds.contains(p) {
                    return Err("point outside index".into());
                }
                check.add(p);
                let at = j * self.l.stride;
                raw[at..at + self.l.stride].copy_from_slice(row);
            }
            if check != b.bounds {
                return Err("block bounds mismatch".into());
            }
        }
        Ok(raw)
    }
    fn read_block(
        &self,
        b: &Block,
        fields: Option<&[usize]>,
        first: u64,
    ) -> Result<(Vec<u8>, Vec<usize>, u64)> {
        if self.models.is_some() {
            return self.ray_block(b);
        }
        let mut dec = zstd::bulk::Decompressor::new().map_err(io)?;
        let mut data = vec![0; b.n * self.l.stride];
        let mut map = Vec::new();
        let mut at = b.offset;
        let mut read = 0;
        let mut needed = vec![fields.is_none(); b.columns.len()];
        needed[0] = true;
        if let Some(fields) = fields {
            for &k in fields {
                needed[k + 1] = true;
                if b.columns[k + 1].derived() {
                    for &d in self.index.rules[k].as_ref().unwrap().needs() {
                        needed[d + 1] = true
                    }
                }
            }
        }
        let label = if b.patch.is_some() {
            ply::label_index(&self.l.h)?.map(|k| k + 1)
        } else {
            None
        };
        let mut bytes = Vec::new();
        for (i, base) in b.columns.iter().enumerate() {
            let (c, start) = match &b.patch {
                Some(p) if label == Some(i) => {
                    // A full audit must cover the superseded base label as well.
                    // Sparse views use the verified active column only.
                    if fields.is_none() {
                        bytes.resize(base.bytes as usize, 0);
                        self.source.read_exact_at(at, &mut bytes)?;
                        if crc32c::crc32c(&bytes) != base.crc {
                            return Err("OPT damaged base label".into());
                        }
                        read += base.bytes as u64;
                    }
                    (&p.column, p.offset)
                }
                _ => (base, at),
            };
            let n = c.bytes as usize;
            if c.mode == 6 && needed[i..i + 3].iter().any(|&x| x) {
                bytes.resize(n, 0);
                self.source.read_exact_at(start, &mut bytes)?;
                read += n as u64;
                if crc32c::crc32c(&bytes) != c.crc {
                    return Err("OPT damaged vector block".into());
                }
                let table = palette::decode(&bytes, b.n, &mut dec)?;
                let off = self.l.offsets[i - 1];
                for (j, row) in data.chunks_exact_mut(self.l.stride).enumerate() {
                    row[off..off + 12].copy_from_slice(palette::row(&table, b.n, j)?);
                }
            } else if needed[i] && c.mode < 5 {
                bytes.resize(n, 0);
                self.source.read_exact_at(start, &mut bytes)?;
                read += n as u64;
                let w = self.l.width(i);
                // A constant attribute needs only its literal. Still verify
                // the same encoded size and CRC before fanning it out.
                if i != 0 && c.mode == 0 {
                    if n != w || crc32c::crc32c(&bytes) != c.crc {
                        return Err("OPT damaged attribute".into());
                    }
                    if bytes.iter().any(|&v| v != 0) {
                        let off = self.l.offsets[i - 1];
                        for row in data.chunks_exact_mut(self.l.stride) {
                            row[off..off + w].copy_from_slice(&bytes);
                        }
                    }
                    at += base.bytes as u64;
                    continue;
                }
                let vals = c.unpack(&bytes, b.n, w, &mut dec)?;
                if i == 0 {
                    map = vals.into_iter().map(|v| v as usize).collect();
                } else {
                    let off = self.l.offsets[i - 1];
                    for (j, row) in data.chunks_exact_mut(self.l.stride).enumerate() {
                        let v = vals[j];
                        row[off..off + w].copy_from_slice(&v.to_le_bytes()[..w]);
                    }
                }
            }
            at += base.bytes as u64;
        }
        for (k, c) in b.columns.iter().skip(1).enumerate() {
            if needed[k + 1] && c.derived() {
                let rule = self.index.rules[k].as_ref().unwrap();
                let off = self.l.offsets[k];
                let w = self.l.width(k + 1);
                for (row, &j) in data.chunks_exact_mut(self.l.stride).zip(&map) {
                    let v = rule.eval(&self.l, row, first + j as u64);
                    row[off..off + w].copy_from_slice(&v.to_le_bytes()[..w]);
                }
            }
        }
        if let Some(model) = &b.model {
            model.apply(&self.l, &mut data);
        }
        Ok((data, map, read))
    }
    fn query(&self, area: Bounds) -> Result<Value> {
        if !area.valid() {
            return Err("OPT invalid query bounds".into());
        }
        let mut fields = self.l.xyz.to_vec();
        let h = &self.l.h;
        use ply::Identity;
        let identity = Identity::resolve(h)?;
        match identity {
            Identity::Pair(a, b) => fields.extend([a, b]),
            Identity::Single(i) => fields.push(i),
            Identity::Row => (),
        }
        let mut ids = Vec::new();
        let mut count = 0u64;
        let mut read = 0u64;
        let mut blocks = 0usize;
        let stripes: Vec<_> = self
            .index
            .stripes
            .iter()
            .filter(|s| s.groups.iter().any(|g| g.intersects(&area)))
            .collect();
        let largest = stripes
            .iter()
            .flat_map(|s| &s.blocks)
            .map(|b| b.n * self.l.stride)
            .max()
            .unwrap_or(1);
        let lanes = api::workers().min(((256 << 20) / largest).max(1));
        pipeline::ordered(
            stripes.len(),
            lanes,
            Ok,
            |i| {
                let s = stripes[i];
                let mut ids = Vec::new();
                let mut count = 0u64;
                let mut read = 0u64;
                let mut blocks = 0usize;
                let mut seen = vec![false; s.n];
                for b in s
                    .blocks
                    .chunks(8)
                    .zip(&s.groups)
                    .filter(|(_, g)| g.intersects(&area))
                    .flat_map(|(batch, _)| batch)
                    .filter(|b| b.bounds.intersects(&area))
                {
                    if self.models.is_some() {
                        read += self.query_ray(b, s, &area, &mut seen, &mut ids, &mut count)?;
                        blocks += 1;
                        continue;
                    }
                    let (rows, map, bytes) = self.read_block(b, Some(&fields), s.first)?;
                    blocks += 1;
                    read += bytes;
                    for (row, j) in rows.chunks_exact(self.l.stride).zip(map) {
                        let p = self.l.position(row);
                        if j >= s.n
                            || std::mem::replace(&mut seen[j], true)
                            || !b.bounds.contains(p)
                        {
                            return Err("OPT invalid query row".into());
                        }
                        if !area.contains(p) {
                            continue;
                        }
                        count += 1;
                        if ids.len() < 32 {
                            let ordinal = s.first + j as u64;
                            let id = match identity {
                                Identity::Row => ordinal,
                                Identity::Pair(a, b) => {
                                    self.l.field(row, a) | (self.l.field(row, b) << 32)
                                }
                                Identity::Single(i) => {
                                    let v = number(h.properties[i].kind, self.l.field(row, i));
                                    if v < 0. {
                                        return Err("negative source ID".into());
                                    }
                                    v as u64
                                }
                            };
                            ids.push(
                                json!({"row":ordinal.to_string(),"id":id.to_string(),"xyz":p}),
                            );
                        }
                    }
                }
                Ok((blocks, read, count, ids))
            },
            |_, (n, bytes, hits, examples)| {
                blocks += n;
                read += bytes;
                count += hits;
                ids.extend(examples.into_iter().take(32 - ids.len()));
                Ok(())
            },
        )?;
        Ok(
            json!({"blocksRead":blocks,"payloadBytesRead":read,"matches":count,"examples":ids,"scope":"matching XYZ and identity columns; full SHA not checked"}),
        )
    }
}
fn read_at(file: &File, mut at: u64, mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(file, buf, at).map_err(io)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(file, buf, at).map_err(io)?;
        if n == 0 {
            return Err("OPT truncated block".into());
        }
        at += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

mod api;
pub use api::{
    RegisteredReturn, decode, encode, encode_generated, encode_registered, encode_scv10,
    encode_with_axes, info, query, registered_directory, verify, visit_registered,
};

pub mod ffi;
