//! OPT 1.3, registered scanner returns. The prediction is never authoritative.
//! Save the original positive binary32 range, sweep half and integer addresses,
//! then the exact wrapping integer differences to the three binary64 words.
//! A leaf has its own predictor reset and one bounded, checksummed Zstd frame.
use super::*;

pub(super) const MAGIC: &[u8; 8] = b"OPTC\x01\x03\r\n";
pub(super) const ROW: usize = 39;
const MODE: u8 = 8;
#[path = "scv10.rs"]
mod scv10;
const PLANES: usize = 23;
const MAX_RESIDUAL: usize = 33;
// Keep adjacent significance planes out of the same L1 cache set on ARM.
// The gap is scratch space only and is never written to the OPT file.
fn pitch(n: usize) -> usize {
    if n % 4096 == 0 { n + 64 } else { n }
}

// Read these small arrays with correctly rounded Rust f64 conversion locally.
type Number<'a> = &'a serde_json::value::RawValue;
fn parse_array<const N: usize, E: serde::de::Error>(
    values: [Number<'_>; N],
) -> std::result::Result<[f64; N], E> {
    let mut out = [0.; N];
    for (dst, v) in out.iter_mut().zip(values) {
        *dst = v.get().parse::<f64>().map_err(E::custom)?;
    }
    Ok(out)
}
pub(super) fn array<'de, D: serde::Deserializer<'de>, const N: usize>(
    d: D,
) -> std::result::Result<[f64; N], D::Error>
where
    [Number<'de>; N]: Deserialize<'de>,
{
    parse_array(<[Number<'de>; N]>::deserialize(d)?)
}
fn optional_sweep<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<[f64; 6]>, D::Error> {
    Option::<[Number<'de>; 6]>::deserialize(d)?
        .map(parse_array)
        .transpose()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Station {
    pub id: u16,
    pub uid: String,
    pub job: String,
    pub source_key: String,
    pub returns: u64,
    /// Mode 9 embeds the four original little-endian binary64 values per row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scv10_rings: Option<String>,
    pub rows: u32,
    pub cols: u32,
    /// Centre, signed span, elevation at column 0 and elevation step, in degrees.
    #[serde(deserialize_with = "array")]
    pub raster: [f64; 4],
    /// Store these four binary64 coefficients as-is. Native trig is never
    /// called to recreate the scanner frame on another platform.
    #[serde(deserialize_with = "array")]
    pub axis: [f64; 2],
    #[serde(deserialize_with = "array")]
    pub reflection: [f64; 2],
    pub clockwise: bool,
    #[serde(deserialize_with = "optional_sweep")]
    pub params: Option<[f64; 6]>,
    #[serde(deserialize_with = "array")]
    pub pose: [f64; 16],
}

pub(super) fn matches(l: &Layout) -> bool {
    use ply::Scalar::*;
    let fields = [
        ("x", F64),
        ("y", F64),
        ("z", F64),
        ("red", U8),
        ("green", U8),
        ("blue", U8),
        ("intensity", U8),
        ("station_id", U16),
        ("row_index", U32),
        ("column_index", U32),
        ("rtc360_flags", U8),
    ];
    l.stride == ROW
        && l.h.properties.len() == fields.len()
        && l.h.properties.iter().zip(fields).all(|(p, (name, k))| {
            p.name == name && std::mem::discriminant(&p.kind) == std::mem::discriminant(&k)
        })
}

struct Model {
    s: Station,
    az: Vec<(f64, f64)>,
    el: Vec<(f64, f64)>,
    rings: Vec<[f64; 4]>,
}
use base64::{Engine, engine::general_purpose::STANDARD};

// The raster uses native sin/cos on the acquisition platform. Usually the
// portable table is identical. Store even 1 ULP differences in the axes so
// that all three *pre*-registration binary64 components are recoverable too.
fn angles(s: &Station) -> impl Iterator<Item = f64> + '_ {
    let [center, span, elev, step] = s.raster;
    (0..s.rows)
        .map(move |r| (center + (r as f64 / s.rows as f64 - 0.5) * span).to_radians())
        .chain((0..s.cols).map(move |c| (elev + c as f64 * step).to_radians()))
}
pub(super) fn capture(stations: &[Station]) -> Result<Vec<String>> {
    if stations.len() > 256
        || stations
            .iter()
            .map(|s| s.rows as u64 + s.cols as u64)
            .sum::<u64>()
            > 2_097_152
    {
        return Err("OPT oversized axis directory".into());
    }
    stations
        .iter()
        .map(|s| {
            if s.scv10_rings.is_some() {
                return Ok(String::new());
            }
            let mut data = Vec::new();
            let mut next = 0;
            for (i, theta) in angles(s).enumerate() {
                let (a, b) = theta.sin_cos();
                let (u, v) = libm::sincos(theta);
                let (x, y) = (a.to_bits() ^ u.to_bits(), b.to_bits() ^ v.to_bits());
                if x | y != 0 {
                    put_var((i - next) as u64, &mut data);
                    put_var(x, &mut data);
                    put_var(y, &mut data);
                    next = i + 1;
                }
            }
            Ok(STANDARD.encode(data))
        })
        .collect()
}
type Table = Vec<(f64, f64)>;
fn build_axes(s: &Station, fix: &str) -> Result<(Table, Table)> {
    let n = s.rows as usize + s.cols as usize;
    if fix.len() > n * 32 + 4 {
        return Err("OPT oversized axes".into());
    }
    let bytes = STANDARD.decode(fix).map_err(|e| e.to_string())?;
    let mut rest = bytes.as_slice();
    let mut next = next_change(&mut rest, 0, n)?;
    let mut a = Vec::with_capacity(n);
    for (i, theta) in angles(s).enumerate() {
        let (mut x, mut y) = libm::sincos(theta);
        if i == next {
            x = f64::from_bits(x.to_bits() ^ var(&mut rest)?);
            y = f64::from_bits(y.to_bits() ^ var(&mut rest)?);
            if !(x.abs() <= 1. && y.abs() <= 1.) {
                return Err("OPT invalid axis".into());
            }
            next = next_change(&mut rest, i + 1, n)?;
        }
        a.push((x, y));
    }
    let el = a.split_off(s.rows as usize);
    Ok((a, el))
}
pub(super) fn proof(tags: &[u64]) -> String {
    let mut h = Sha256::new();
    let mut buf = [0u8; 8192];
    for chunk in tags.chunks(buf.len() / 8) {
        for (dst, t) in buf.chunks_exact_mut(8).zip(chunk) {
            dst.copy_from_slice(&t.to_le_bytes())
        }
        h.update(&buf[..chunk.len() * 8]);
    }
    hex(h.finalize())
}
pub(super) struct Models(Vec<Option<Model>>, usize, u8);
impl Models {
    pub fn new(l: &Layout, stations: &[Station], fixes: &[String]) -> Result<Self> {
        if !matches(l)
            || stations.is_empty()
            || stations.len() > 256
            || stations.len() != fixes.len()
        {
            return Err("OPT ray layout".into());
        }
        let mut out = Vec::new();
        let scv10 = stations[0].scv10_rings.is_some();
        let mut axes = 0;
        let mut ids = std::collections::HashSet::new();
        for (source, fix) in stations.iter().zip(fixes) {
            let s = source.clone();
            let [center, span, elev, step] = s.raster;
            axes += s.rows as usize + s.cols as usize;
            if axes > 2_097_152
                || !(1..=65536).contains(&s.rows)
                || !(1..=65536).contains(&s.cols)
                || s.returns == 0
                || s.returns > s.rows as u64 * s.cols as u64
                || s.uid.is_empty()
                || s.uid.len() > 512
                || s.job.len() > 512
                || !ids.insert((s.job.clone(), s.uid.clone()))
                || s.source_key.len() != 64
                || !s.source_key.bytes().all(|c| c.is_ascii_hexdigit())
                || s.id == 0
                || s.id > 256
                || s.scv10_rings.is_some() != scv10
                || !scv10
                    && !(center.abs() <= 720.
                        && span.abs() > 0.
                        && span.abs() <= 400.
                        && elev.abs() <= 900.
                        && step > 0.
                        && step * s.cols as f64 <= 360.000001)
                || s.axis.iter().chain(&s.reflection).any(|a| !(a.abs() <= 1.))
                || s.pose
                    .iter()
                    .chain(s.params.iter().flatten())
                    .any(|a| !a.is_finite())
            {
                return Err("OPT invalid ray model".into());
            }
            let id = s.id as usize;
            if out.len() <= id {
                out.resize_with(id + 1, || None)
            }
            if out[id].is_some() {
                return Err("OPT duplicate ray station".into());
            }
            let (az, el, rings) = if scv10 {
                (vec![], vec![], scv10::parse(&s, fix)?)
            } else {
                let (az, el) = build_axes(&s, fix)?;
                (az, el, vec![])
            };
            out[id] = Some(Model { s, az, el, rings });
        }
        Ok(Self(
            out,
            stations.iter().map(|s| s.cols as usize).max().unwrap(),
            if scv10 { scv10::MODE } else { MODE },
        ))
    }
    pub(super) fn mode(&self) -> u8 {
        self.2
    }
    pub(super) fn measurement(
        &self,
        id: u16,
        row: u32,
        col: u32,
        tag: u32,
    ) -> Result<(Xyz, Option<u32>)> {
        let m = self.get(id)?;
        if row >= m.s.rows || col >= m.s.cols {
            return Err("OPT raw address".into());
        }
        if self.2 == scv10::MODE {
            return Ok((
                scv10::local(m.rings[row as usize], col, tag)?,
                Some(scv10::ticks(tag)?),
            ));
        }
        let depth = f32::from_bits(tag & 0x7fff_ffff);
        Ok((m.local(row, col, depth), None))
    }
    #[inline]
    fn get(&self, id: u16) -> Result<&Model> {
        self.0
            .get(id as usize)
            .and_then(Option::as_ref)
            .ok_or_else(|| "OPT unknown ray station".into())
    }
}

impl Model {
    #[inline]
    fn local(&self, row: u32, col: u32, depth: f32) -> Xyz {
        let (sa, ca) = self.az[row as usize];
        let (se, ce) = self.el[col as usize];
        let r = depth as f64;
        [r * ce * sa, r * ce * ca, r * se]
    }
    // Mirror the registered scanner projection with a pinned portable math
    // implementation. Any difference from the exporting platform is stored.
    #[inline]
    fn predict(&self, row: u32, col: u32, tag: u32) -> Result<Xyz> {
        if !self.rings.is_empty() {
            let ring = *self
                .rings
                .get(row as usize)
                .ok_or("OPT SCV10 missing ring")?;
            if col >= self.s.cols {
                return Err("OPT SCV10 invalid column".into());
            }
            let q = scv10::local(ring, col, tag)?;
            let p = &self.s.pose;
            return Ok(std::array::from_fn(|k| {
                p[k] * q[0] + p[4 + k] * q[1] + p[8 + k] * q[2] + p[12 + k]
            }));
        }
        let depth = f32::from_bits(tag & 0x7fff_ffff);
        if !(depth > 0. && depth.is_finite()) || row >= self.s.rows || col >= self.s.cols {
            return Err("OPT ray out of range".into());
        }
        let [u, v, z] = self.local(row, col, depth).map(|t| t as f32 as f64);
        let [sin, cos] = self.s.reflection;
        let x = -cos * u + sin * v;
        let y = sin * u + cos * v;
        let mut q = [x, y, z];
        if let Some([h, e, c, t, d, w]) = self.s.params {
            let r2 = x * x + y * y;
            let radius = r2.sqrt();
            let range = (r2 + z * z).sqrt();
            if radius > 1e-10 && range.is_finite() {
                let [a, b] = self.s.axis;
                let (ux, uy) = (x / radius, y / radius);
                let along = a * ux + b * uy;
                let cross = a * uy - b * ux;
                let face = if along.abs() < 0.05 {
                    if (tag >> 31 != 0) ^ self.s.clockwise {
                        -cross.signum()
                    } else {
                        cross.signum()
                    }
                } else {
                    along.signum()
                };
                let horiz = libm::atan2(face * cross, face * along);
                let vert = -face * libm::atan2(radius, z);
                let lateral = radius * (h * horiz + d * vert) + face * range * c + t * z;
                let up = e + w * vert;
                let a = x - uy * lateral + (-ux * z * face) * up;
                let b = y + ux * lateral + (-uy * z * face) * up;
                let c = z + (radius * face) * up;
                let scale = range / (a * a + b * b + c * c).sqrt();
                q = [a * scale, b * scale, c * scale];
            }
        }
        let p = &self.s.pose;
        Ok(std::array::from_fn(|k| {
            p[k] * q[0] + p[4 + k] * q[1] + p[8 + k] * q[2] + p[12 + k]
        }))
    }
}

#[inline]
fn zig(n: u32) -> u32 {
    (n << 1) ^ ((n as i32 >> 31) as u32)
}
#[inline]
fn unzig(n: u32) -> u32 {
    (n >> 1) ^ 0u32.wrapping_sub(n & 1)
}
#[inline]
fn put_var(mut n: u64, out: &mut Vec<u8>) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7
    }
    out.push(n as u8);
}
#[inline]
fn var(input: &mut &[u8]) -> Result<u64> {
    let mut v = 0;
    for shift in (0..64).step_by(7) {
        let (&b, tail) = input.split_first().ok_or("OPT short correction")?;
        if shift == 63 && b > 1 || shift != 0 && b == 0 {
            return Err("OPT invalid correction".into());
        }
        *input = tail;
        v |= ((b & 127) as u64) << shift;
        if b < 128 {
            return Ok(v);
        }
    }
    Err("OPT long correction".into())
}
fn next_change(res: &mut &[u8], from: usize, n: usize) -> Result<usize> {
    if res.is_empty() {
        return Ok(n);
    }
    from.checked_add(var(res)? as usize)
        .filter(|&i| i < n)
        .ok_or_else(|| "OPT invalid correction offset".into())
}
#[inline]
fn put<const N: usize>(bytes: &mut [u8], n: usize, base: usize, i: usize, word: [u8; N]) {
    for j in 0..N {
        bytes[(base + j) * n + i] = word[j]
    }
}
#[inline]
fn get<const N: usize>(bytes: &[u8], n: usize, base: usize, i: usize) -> [u8; N] {
    std::array::from_fn(|j| bytes[(base + j) * n + i])
}
#[inline]
pub(super) fn xyz(b: &[u8]) -> Xyz {
    std::array::from_fn(|j| f64::from_le_bytes(b[8 * j..8 * j + 8].try_into().unwrap()))
}
// Predict from the preceding raster line where it is present in this leaf.
// Holes, station boundaries and repeated returns fall back to the last sample.
#[derive(Clone, Copy, Default)]
struct Sample {
    station: u16,
    row: u16,
    tag: u32,
    color: [u8; 4],
}
struct History {
    above: Vec<Sample>,
    last: Sample,
}
impl History {
    fn new(models: &Models) -> Self {
        Self {
            above: vec![Sample::default(); models.1],
            last: Sample::default(),
        }
    }
    #[inline]
    fn at(&self, station: u16, row: u32, col: u32) -> Sample {
        let upper = self.above[col as usize];
        if upper.station == station && upper.row as u32 + 1 == row {
            upper
        } else {
            self.last
        }
    }
    #[inline]
    fn record(&mut self, station: u16, row: u32, col: u32, tag: u32, color: [u8; 4]) {
        self.last = Sample {
            station,
            row: row as u16,
            tag,
            color,
        };
        self.above[col as usize] = self.last;
    }
}
pub(super) fn pack(
    models: &Models,
    raw: &[u8],
    tags: &[u64],
    order: &[u64],
    z: &mut zstd::bulk::Compressor,
) -> Result<(Block, Vec<u8>)> {
    let n = order.len();
    let stride = pitch(n);
    let mut planes = Vec::with_capacity(PLANES * stride + 4096);
    planes.resize(PLANES * stride, 0u8);
    let mut bounds = Bounds::empty();
    let (mut prev_id, mut prev_pixel) = (0u32, 0u32);
    let mut display = 0;
    let mut history = History::new(models);
    let shift = order
        .iter()
        .fold(0u32, |v, &id| v | tags[id as usize] as u32)
        .trailing_zeros();
    planes.push(shift as u8);
    let mut next = 0;
    let mut last_holes = 0u32;
    for (i, &row_id) in order.iter().enumerate() {
        let id = row_id as u32;
        let b = part(raw, ROW, id);
        let p = xyz(b);
        bounds.add(p);
        let tag = tags[id as usize] as u32;
        let ordinal = (tags[id as usize] >> 32) as u32;
        let station = u16::from_le_bytes(b[28..30].try_into().unwrap());
        let row = u32::from_le_bytes(b[30..34].try_into().unwrap());
        let col = u32::from_le_bytes(b[34..38].try_into().unwrap());
        let model = models.get(station)?;
        let pred = model.predict(row, col, tag)?;
        let delta: [u64; 3] =
            std::array::from_fn(|j| p[j].to_bits().wrapping_sub(pred[j].to_bits()));
        if delta != [0; 3] {
            put_var((i - next) as u64, &mut planes);
            for v in delta {
                put_var((v << 1) ^ ((v as i64 >> 63) as u64), &mut planes)
            }
            next = i + 1;
        }
        // Local acquisition order keeps pixel and source gaps correlated.
        let step = id - prev_id;
        let pixel = row * model.s.cols + col;
        if ordinal as u64 >= model.s.returns || ordinal > pixel {
            return Err("OPT invalid RAW ordinal".into());
        }
        let holes = pixel - ordinal;
        put(
            &mut planes,
            stride,
            19,
            i,
            holes.wrapping_sub(last_holes).to_le_bytes(),
        );
        last_holes = holes;
        put(&mut planes, stride, 0, i, step.to_le_bytes());
        put(
            &mut planes,
            stride,
            4,
            i,
            pixel
                .wrapping_sub(prev_pixel)
                .wrapping_sub(step)
                .to_le_bytes(),
        );
        let prev = history.at(station, row, col);
        put(
            &mut planes,
            stride,
            8,
            i,
            zig((tag >> shift).wrapping_sub(prev.tag)).to_le_bytes(),
        );
        put(&mut planes, stride, 12, i, station.to_le_bytes());
        let rgb = [
            b[25],
            b[24].wrapping_sub(b[25]),
            b[26].wrapping_sub(b[25]),
            b[27],
        ];
        for k in 0..4 {
            planes[(14 + k) * stride + i] = rgb[k].wrapping_sub(prev.color[k])
        }
        planes[18 * stride + i] = b[38];
        display += usize::from(b[38] & 4 != 0);
        history.record(station, row, col, tag >> shift, rgb);
        prev_id = id;
        prev_pixel = pixel;
    }
    if stride != n {
        for k in 1..PLANES {
            planes.copy_within(k * stride..k * stride + n, k * n);
        }
        planes.copy_within(PLANES * stride.., PLANES * n);
        planes.truncate(planes.len() - PLANES * (stride - n));
    }
    let bytes = z.compress(&planes).map_err(io)?;
    let col = Column {
        mode: models.mode(),
        crc: crc32c::crc32c(&bytes),
        bytes: bytes.len() as u32,
    };
    Ok((
        Block {
            display_rows: Some(display),
            patch: None,
            model: None,
            offset: 0,
            n,
            bounds,
            columns: vec![col],
        },
        bytes,
    ))
}
pub(super) fn valid(b: &Block, models: &Models) -> bool {
    b.columns.len() == 1
        && b.patch.is_none()
        && b.model.is_none()
        && b.columns[0].mode == models.mode()
        && b.columns[0].bytes > 0
        && b.columns[0].bytes as usize
            <= zstd::zstd_safe::compress_bound(1 + b.n * (PLANES + MAX_RESIDUAL))
}

impl Reader {
    pub(super) fn display_rows(&self) -> Option<u64> {
        self.index
            .stripes
            .iter()
            .flat_map(|s| &s.blocks)
            .map(|b| b.display_rows.map(|n| n as u64))
            .sum()
    }
    pub(super) fn rays(
        &self,
        b: &Block,
        emit: impl FnMut(usize, Xyz, [u8; 4], u16, u32, u32, u8, u64) -> Result<()>,
    ) -> Result<u64> {
        self.filtered_rays(b, |_, _, _| Ok(true), emit)
    }
    // Validate the entire stored frame, map, grid and corrections even on a
    // partial view. Only selected rows require the expensive 3D projection.
    pub(super) fn filtered_rays(
        &self,
        b: &Block,
        mut keep: impl FnMut(usize, usize, u8) -> Result<bool>,
        mut emit: impl FnMut(usize, Xyz, [u8; 4], u16, u32, u32, u8, u64) -> Result<()>,
    ) -> Result<u64> {
        let models = self.models.as_ref().ok_or("OPT ray models missing")?;
        let c = &b.columns[0];
        let mut data = vec![0; c.bytes as usize];
        self.source.read_exact_at(b.offset, &mut data)?;
        if crc32c::crc32c(&data) != c.crc {
            return Err("OPT ray CRC mismatch".into());
        }
        let n = b.n;
        let stride = pitch(n);
        let limit = 1 + n * (PLANES + MAX_RESIDUAL);
        let mut words = Vec::with_capacity(limit + PLANES * (stride - n));
        zstd::bulk::Decompressor::new()
            .map_err(io)?
            .decompress_to_buffer(&data, &mut words)
            .map_err(io)?;
        if words.len() > limit {
            return Err("OPT oversized ray frame".into());
        }
        if words.len() <= n * PLANES || words[n * PLANES] > 31 {
            return Err("OPT invalid ray frame".into());
        }
        if stride != n {
            let end = words.len();
            words.resize(end + (stride - n) * PLANES, 0);
            words.copy_within(n * PLANES..end, stride * PLANES);
            for k in (1..PLANES).rev() {
                words.copy_within(k * n..k * n + n, k * stride);
            }
        }
        let (planes, mut rem) = words.split_at(stride * PLANES + 1);
        let shift = planes[stride * PLANES];
        let mut next = next_change(&mut rem, 0, n)?;
        let (mut id, mut pixel) = (0u32, 0u32);
        let mut holes = 0u32;
        let mut display = 0;
        let mut history = History::new(models);
        for i in 0..n {
            let step = u32::from_le_bytes(get(planes, stride, 0, i));
            if i != 0 && step == 0 {
                return Err("OPT repeated source ordinal".into());
            }
            id = id.checked_add(step).ok_or("OPT ordinal overflow")?;
            pixel = pixel
                .wrapping_add(step)
                .wrapping_add(u32::from_le_bytes(get(planes, stride, 4, i)));
            let station = u16::from_le_bytes(get(planes, stride, 12, i));
            let model = models.get(station)?;
            let row = pixel / model.s.cols;
            let col = pixel % model.s.cols;
            holes = holes.wrapping_add(u32::from_le_bytes(get(planes, stride, 19, i)));
            let ordinal = pixel
                .checked_sub(holes)
                .ok_or("OPT invalid skipped cells")?;
            if ordinal as u64 >= model.s.returns {
                return Err("OPT invalid source ordinal".into());
            }
            let prev = history.at(station, row, col);
            let range = prev
                .tag
                .wrapping_add(unzig(u32::from_le_bytes(get(planes, stride, 8, i))));
            if range > u32::MAX >> shift {
                return Err("OPT invalid range code".into());
            }
            let rgb: [u8; 4] =
                std::array::from_fn(|k| prev.color[k].wrapping_add(planes[(14 + k) * stride + i]));
            history.record(station, row, col, range, rgb);
            let color = [
                rgb[1].wrapping_add(rgb[0]),
                rgb[0],
                rgb[2].wrapping_add(rgb[0]),
                rgb[3],
            ];
            display += usize::from(planes[18 * stride + i] & 4 != 0);
            if !keep(i, id as usize, planes[18 * stride + i])? {
                let depth = f32::from_bits((range << shift) & 0x7fff_ffff);
                let ok = if models.mode() == scv10::MODE {
                    scv10::ticks(range << shift).is_ok()
                } else {
                    depth > 0. && depth.is_finite()
                };
                if !ok || row >= model.s.rows {
                    return Err("OPT invalid skipped ray".into());
                }
                if i == next {
                    for _ in 0..3 {
                        var(&mut rem)?;
                    }
                    next = next_change(&mut rem, i + 1, n)?;
                }
                continue;
            }
            let mut p = model.predict(row, col, range << shift)?;
            if i == next {
                for x in &mut p {
                    let w = var(&mut rem)?;
                    let d = (w >> 1) ^ 0u64.wrapping_sub(w & 1);
                    *x = f64::from_bits(x.to_bits().wrapping_add(d));
                }
                next = next_change(&mut rem, i + 1, n)?;
            }
            emit(
                id as usize,
                p,
                color,
                station,
                row,
                col,
                planes[18 * stride + i],
                ((ordinal as u64) << 32) | ((range << shift) as u64),
            )?;
        }
        if b.display_rows.is_some_and(|n| n != display) {
            return Err("OPT display count mismatch".into());
        }
        Ok(c.bytes as u64)
    }
    // Keep the historical "id" and "row" selection/edit contract. The
    // raster address is only unique together with job and station UID.
    pub(super) fn query_ray(
        &self,
        b: &Block,
        s: &Stripe,
        area: &Bounds,
        seen: &mut [bool],
        examples: &mut Vec<serde_json::Value>,
        matches: &mut u64,
    ) -> Result<u64> {
        let models = self.models.as_ref().ok_or("OPT missing scanner metadata")?;
        self.rays(b,|j,p,rgba,station,row,col,flags,tag|{
            if j>=s.n || std::mem::replace(&mut seen[j],true) || !b.bounds.contains(p){
                return Err("OPT invalid query row".into());
            }
            if !area.contains(p){return Ok(())}
            *matches+=1;
            if examples.len()<32{
                let model=models.get(station)?;
                let id=(s.first+j as u64).to_string();
                let range_bits=(tag as u32)&0x7fffffff;
                let depth=f32::from_bits(range_bits);
                let pixel=row as u64*model.s.cols as u64+col as u64;
                let (scanner,ticks)=models.measurement(station,row,col,tag as u32)?;
                let mut source=json!({"job":model.s.job,"stationUid":model.s.uid,"stationNumber":station,
                    "sourceKey":model.s.source_key,"rowIndex":row,"columnIndex":col,"pointId":pixel.to_string(),
                    "validOrdinal":(tag>>32).to_string(),"scannerXYZ":scanner});
                if let Some(d)=ticks{
                    source["scanner"]=json!("RTC700");
                    source["rangeTicks"]=json!(d);
                    source["rangeMetres"]=json!(d as f64*0.0001);
                }else{
                    source["scanner"]=json!("RTC360");
                    source["beforeTurn"]=json!((tag as u32)>>31!=0);
                    source["rangeBits"]=json!(range_bits);
                    source["rangeMetres"]=json!(depth);
                }
                examples.push(json!({"row":id,"id":id,"xyz":p,"rgbIntensity":rgba,"rtc360Flags":flags,
                    "source":source}));
            }
            Ok(())
        })
    }
    pub(super) fn ray_stripe(&self, s: &Stripe) -> Result<Vec<u8>> {
        self.ray_data(s).map(|(data, _)| data)
    }
    pub(super) fn ray_data(&self, s: &Stripe) -> Result<(Vec<u8>, Vec<u64>)> {
        let mut data = vec![0; s.n * ROW];
        // Every valid positive range has a nonzero tag. An unset entry can
        // therefore double as the duplicate/missing source-row bitmap.
        let mut tags = vec![0u64; s.n];
        for b in &s.blocks {
            let mut bounds = Bounds::empty();
            self.rays(b, |id, p, rgba, station, row, col, flags, tag| {
                if id >= s.n || tags[id] != 0 || !b.bounds.contains(p) {
                    return Err("OPT invalid ray row".into());
                }
                tags[id] = tag;
                bounds.add(p);
                let dst = &mut data[id * ROW..(id + 1) * ROW];
                for k in 0..3 {
                    dst[8 * k..8 * k + 8].copy_from_slice(&p[k].to_le_bytes())
                }
                dst[24..28].copy_from_slice(&rgba);
                dst[28..30].copy_from_slice(&station.to_le_bytes());
                dst[30..34].copy_from_slice(&row.to_le_bytes());
                dst[34..38].copy_from_slice(&col.to_le_bytes());
                dst[38] = flags;
                Ok(())
            })?;
            if b.bounds != bounds {
                return Err("OPT inconsistent ray bounds".into());
            }
        }
        if s.ray_proof.as_ref() != Some(&proof(&tags)) {
            return Err("OPT RAW identity or range SHA mismatch".into());
        }
        Ok((data, tags))
    }
    pub(super) fn ray_block(&self, b: &Block) -> Result<(Vec<u8>, Vec<usize>, u64)> {
        self.ray_slots(b, None)
    }
    pub(super) fn ray_slots(
        &self,
        b: &Block,
        slots: Option<&[usize]>,
    ) -> Result<(Vec<u8>, Vec<usize>, u64)> {
        let n = slots.map_or(b.n, |s| s.len());
        if n > b.n {
            return Err("OPT ray slot count".into());
        }
        let mut rows = Vec::with_capacity(n * ROW);
        let mut map = Vec::with_capacity(n);
        let mut next = 0;
        let count = self.filtered_rays(
            b,
            |i, _, _| {
                let keep = slots.is_none_or(|list| list.get(next) == Some(&i));
                if keep {
                    next += 1
                }
                Ok(keep)
            },
            |id, p, color, s, r, c, flags, _| {
                if !b.bounds.contains(p) {
                    return Err("OPT invalid sampled point".into());
                }
                map.push(id);
                for x in p {
                    rows.extend_from_slice(&x.to_le_bytes())
                }
                rows.extend_from_slice(&color);
                rows.extend_from_slice(&s.to_le_bytes());
                rows.extend_from_slice(&r.to_le_bytes());
                rows.extend_from_slice(&c.to_le_bytes());
                rows.push(flags);
                Ok(())
            },
        )?;
        if next != n {
            return Err("OPT invalid ray slots".into());
        }
        Ok((rows, map, count))
    }
}
