use super::*;

pub(super) fn digest(path: &Path) -> Result<String> {
    let mut f = File::open(path).map_err(io)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 2 << 20];
    loop {
        let n = f.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex(hash.finalize()))
}

pub(super) fn workers() -> usize {
    thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4)
        .clamp(1, 16)
}

/// Write a new OPT 1.2 file from a binary scalar PLY. Verify before publication.
pub fn encode(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<Value> {
    let src = src.as_ref();
    let clock = Instant::now();
    let mut result = publish::transaction(src, dst.as_ref(), "opt", |part, _| {
        let n = workers();
        let mut meta = encode_file(src, part, n)?;
        let generated = meta["seconds"].take();
        let check = Instant::now();
        let read = Reader::open(part)?;
        let (logical, data) = thread::scope(|s| -> Result<(String, String)> {
            let stored = s.spawn(|| digest(part));
            let compare = s.spawn(|| read.check_ply(src, n));
            let restored = read.restore(std::io::sink(), n)?;
            if restored != compare.join().map_err(|_| "source hash worker stopped")?? {
                return Err("source SHA mismatch".into());
            }
            Ok((
                restored,
                stored.join().map_err(|_| "digest worker stopped")??,
            ))
        })?;
        meta["logicalSha256"] = json!(logical);
        meta["fileSha256"] = json!(data);
        meta["encodeSeconds"] = generated;
        meta["checkSeconds"] = json!(check.elapsed().as_secs_f64());
        meta["seconds"] = json!(clock.elapsed().as_secs_f64());
        Ok(meta)
    })?;
    result["seconds"] = json!(clock.elapsed().as_secs_f64());
    Ok(result)
}

/// The producer supplies a canonical PLY stream. Hash it at the writer,
/// then independently decode the entire archive before making it visible.
/// Provide an existing, immutable file to anchor the output transaction.
pub fn encode_generated(
    report: &Path,
    output: &Path,
    bytes: u64,
    produce: impl FnOnce(&mut dyn Write) -> Result<()> + Send,
) -> Result<Value> {
    generated(report, output, bytes, produce)
}

// Ordering follows valid scanner returns. Cropping and layer filtering
// may leave holes, but cannot duplicate or renumber the retained returns.
struct SourceOrder {
    width: [u32; 257],
    previous: [Option<(u32, u32)>; 257],
}
impl SourceOrder {
    fn new(stations: &[RayStation]) -> Result<Self> {
        let mut s = Self {
            width: [0; 257],
            previous: [None; 257],
        };
        for station in stations {
            let width = s
                .width
                .get_mut(station.id as usize)
                .ok_or("OPT invalid station number")?;
            if *width != 0 || station.id == 0 || !(1..=65536).contains(&station.cols) {
                return Err("OPT invalid station directory".into());
            }
            *width = station.cols;
        }
        Ok(s)
    }
    fn next(&mut self, station: u16, row: u32, column: u32, ordinal: u32) -> Result<u32> {
        let idx = station as usize;
        let &width = self.width.get(idx).ok_or("OPT invalid source station")?;
        if column >= width || row > 65535 {
            return Err("OPT invalid source address".into());
        }
        let pixel = row * width + column;
        if ordinal > pixel
            || self.previous[idx]
                .is_some_and(|(p, n)| pixel <= p || ordinal <= n || pixel - p < ordinal - n)
        {
            return Err("OPT invalid source order".into());
        }
        self.previous[idx] = Some((pixel, ordinal));
        Ok(pixel)
    }
}

/// Registered 39-byte rows use the same authoritative stream as a PLY
/// export. Send one owned stripe directly to a spatial worker. The source
/// hash covers the original byte stream, and the range proof covers the tags.
pub fn encode_registered(
    report: &Path,
    output: &Path,
    header: &[u8],
    stations: Vec<RayStation>,
    produce: impl FnOnce(&mut dyn FnMut([u8; 39], f32, bool, u64) -> Result<()>) -> Result<()> + Send,
) -> Result<Value> {
    let corrections = ray::capture(&stations)?;
    encode_with_axes(report, output, header, stations, corrections, produce)
}

/// Return the format's station directory and paired correction tables.
/// Preserve their order when re-encoding a selection on another platform.
pub fn registered_directory(src: impl AsRef<Path>) -> Result<(Vec<RayStation>, Vec<String>)> {
    let r = Reader::open(src.as_ref())?;
    if r.models.is_none() {
        return Err("OPT 1.3 required".into());
    }
    Ok((r.index.rays, r.index.axis_corrections))
}

/// Encode mode 8 with the original portable angle corrections. Supply one
/// per station, in the same order, for the exact raster in the directory.
pub fn encode_with_axes(
    report: &Path,
    output: &Path,
    header: &[u8],
    stations: Vec<RayStation>,
    corrections: Vec<String>,
    produce: impl FnOnce(&mut dyn FnMut([u8; 39], f32, bool, u64) -> Result<()>) -> Result<()> + Send,
) -> Result<Value> {
    if stations.iter().any(|s| s.scv10_rings.is_some()) {
        return Err("OPT expected SCV6 stations".into());
    }
    encode_tagged(report, output, header, stations, corrections, |write| {
        produce(&mut |b, range, before, ordinal| {
            if !(range > 0. && range.is_finite()) {
                return Err("OPT invalid source range".into());
            }
            write(b, range.to_bits() | ((before as u32) << 31), ordinal)
        })
    })
}

/// The raw SCV10 range is an integer count of 0.1 mm ticks. Both the
/// supplied scanner-local position and the registered row must round-trip.
pub fn encode_scv10(
    report: &Path,
    output: &Path,
    header: &[u8],
    stations: Vec<RayStation>,
    produce: impl FnOnce(&mut dyn FnMut([u8; 39], u32, [f64; 3], u64) -> Result<()>) -> Result<()>
    + Send,
) -> Result<Value> {
    if stations.iter().any(|s| s.scv10_rings.is_none()) {
        return Err("OPT expected SCV10 stations".into());
    }
    let models = ray::Models::new(&layout(header)?, &stations, &ray::capture(&stations)?)?;
    let corrections = ray::capture(&stations)?;
    encode_tagged(report, output, header, stations, corrections, |write| {
        produce(&mut |b, ticks, local, ordinal| {
            write(b, models.scv10_tag(&b, ticks, local)?, ordinal)
        })
    })
}
fn encode_tagged(
    report: &Path,
    output: &Path,
    header: &[u8],
    stations: Vec<RayStation>,
    corrections: Vec<String>,
    produce: impl FnOnce(&mut dyn FnMut([u8; 39], u32, u64) -> Result<()>) -> Result<()> + Send,
) -> Result<Value> {
    let l = layout(header)?;
    if !ray::matches(&l) {
        return Err("OPT unsupported ray source".into());
    }
    let size = l.size(header.len())?;
    let count = l.h.count;
    let mut order = SourceOrder::new(&stations)?;
    checked_archive(report, output, |part, n| {
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        thread::scope(|scope| -> Result<_> {
            let raw = scope.spawn(move || -> Result<String> {
                let mut sha = Sha256::new();
                sha.update(header);
                let capacity = count.min(MAX_ROWS as u64) as usize;
                let mut rows = Vec::with_capacity(capacity * ray::ROW);
                let mut tags = Vec::with_capacity(capacity);
                let mut left = count;
                produce(&mut |row, tag, ordinal| {
                    if left == 0 || tag == 0 || ordinal > u32::MAX as u64 {
                        return Err("OPT invalid source return".into());
                    }
                    order.next(
                        u16::from_le_bytes(row[28..30].try_into().unwrap()),
                        u32::from_le_bytes(row[30..34].try_into().unwrap()),
                        u32::from_le_bytes(row[34..38].try_into().unwrap()),
                        ordinal as u32,
                    )?;
                    rows.extend_from_slice(&row);
                    tags.push((ordinal << 32) | u64::from(tag));
                    left -= 1;
                    if tags.len() == MAX_ROWS || left == 0 {
                        sha.update(&rows);
                        tx.send((std::mem::take(&mut rows), std::mem::take(&mut tags)))
                            .map_err(|_| "OPT ray reader stopped")?;
                        let next = left.min(MAX_ROWS as u64) as usize;
                        rows.reserve(next * ray::ROW);
                        tags.reserve(next);
                    }
                    Ok(())
                })?;
                if left != 0 {
                    return Err("OPT short ray source".into());
                }
                Ok(hex(sha.finalize()))
            });
            let packed = encode_rows(header, size, part, n, Some(((stations, corrections), rx)));
            let digest = raw.join().map_err(|_| "point stream worker stopped")??;
            Ok((packed?, digest))
        })
    })
}

fn generated(
    report: &Path,
    output: &Path,
    bytes: u64,
    produce: impl FnOnce(&mut dyn Write) -> Result<()> + Send,
) -> Result<Value> {
    // A bounded pool replaces the kernel pipe. The camera stream already
    // emits buffered records, so one transfer hands over a complete MiB.
    struct Feed {
        tx: std::sync::mpsc::SyncSender<Vec<u8>>,
        free: std::sync::mpsc::Receiver<Vec<u8>>,
        sha: Sha256,
    }
    impl Write for Feed {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.is_empty() {
                return Ok(0);
            }
            let closed = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
            let mut buf = self.free.recv().map_err(|_| closed())?;
            let n = bytes.len().min(1 << 20);
            buf.clear();
            buf.extend_from_slice(&bytes[..n]);
            self.sha.update(&buf);
            self.tx.send(buf).map_err(|_| closed())?;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    struct Input {
        rx: std::sync::mpsc::Receiver<Vec<u8>>,
        recycle: std::sync::mpsc::SyncSender<Vec<u8>>,
        chunk: Vec<u8>,
        offset: usize,
    }
    impl std::io::BufRead for Input {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            if self.offset == self.chunk.len() {
                if !self.chunk.is_empty() {
                    let _ = self.recycle.send(std::mem::take(&mut self.chunk));
                }
                self.chunk = self.rx.recv().unwrap_or_default();
                self.offset = 0;
            }
            Ok(&self.chunk[self.offset..])
        }
        fn consume(&mut self, n: usize) {
            self.offset += n
        }
    }
    impl Read for Input {
        fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
            let page = self.fill_buf()?;
            let n = page.len().min(dst.len());
            dst[..n].copy_from_slice(&page[..n]);
            self.consume(n);
            Ok(n)
        }
    }
    checked_archive(report, output, |part, n| {
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        let (recycle, free) = std::sync::mpsc::sync_channel(4);
        for _ in 0..4 {
            recycle
                .send(Vec::with_capacity(1 << 20))
                .map_err(|_| "OPT buffer pool")?;
        }
        let input = Input {
            rx,
            recycle,
            chunk: Vec::new(),
            offset: 0,
        };
        thread::scope(|scope| -> Result<_> {
            let raw = scope.spawn(move || -> Result<_> {
                let mut sink = Feed {
                    tx,
                    free,
                    sha: Sha256::new(),
                };
                produce(&mut sink)?;
                Ok(hex(sink.sha.finalize()))
            });
            // Moving both channel endpoints into the reader also releases a
            // back-pressured producer on any header, compression or I/O error.
            let packed = encode_rows(input, bytes, part, n, None);
            let digest = raw.join().map_err(|_| "point stream worker stopped")??;
            Ok((packed?, digest))
        })
    })
}

fn checked_archive(
    report: &Path,
    output: &Path,
    compress: impl FnOnce(&Path, usize) -> Result<(Value, String)>,
) -> Result<Value> {
    let clock = Instant::now();
    let mut receipt = publish::transaction(report, output, "opt", |part, _| {
        let n = workers();
        let (mut meta, source) = compress(part, n)?;
        if meta["logicalSha256"] != source {
            return Err("OPT source stream hash mismatch".into());
        }
        let generated = meta["seconds"].take();
        let verify = Instant::now();
        let check = Reader::open(part)?;
        let physical = thread::scope(|scope| -> Result<String> {
            let bytes = scope.spawn(|| digest(part));
            let recovered = check.restore(std::io::sink(), n)?;
            if source != recovered {
                return Err("OPT decoded source hash mismatch".into());
            }
            bytes.join().map_err(|_| "OPT hash worker stopped")?
        })?;
        meta["fileSha256"] = json!(physical);
        meta["encodeSeconds"] = generated;
        meta["checkSeconds"] = json!(verify.elapsed().as_secs_f64());
        Ok(meta)
    })?;
    receipt["seconds"] = json!(clock.elapsed().as_secs_f64());
    Ok(receipt)
}

/// Restore the complete original PLY in source order and read the result back.
pub fn decode(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<Value> {
    let src = src.as_ref();
    let clock = Instant::now();
    let mut result = publish::transaction(src, dst.as_ref(), "ply", |part, pending| {
        let r = Reader::open(src)?;
        let delayed = pending.is_some();
        let mut output = if let Some((file, head)) = pending {
            head.copy_from_slice(&r.index.header.as_bytes()[..8]);
            file.try_clone().map_err(io)?
        } else {
            fresh(part)?
        };
        let n = workers();
        let (sha, physical) = thread::scope(|s| -> Result<_> {
            let input = s.spawn(|| digest(src));
            let sha = r.stream(&mut output, n, delayed)?;
            output.sync_all().map_err(io)?;
            Ok((
                sha,
                input.join().map_err(|_| "source hash worker stopped")??,
            ))
        })?;
        drop(output);
        let restored = clock.elapsed().as_secs_f64();
        if r.check_output(part, n, delayed)? != sha {
            return Err("restored PLY SHA mismatch".into());
        }
        Ok(
            json!({"pointCount":r.l.h.count,"workers":n,"logicalSha256":sha,"fileSha256":physical,"restoreSeconds":restored,"seconds":clock.elapsed().as_secs_f64()}),
        )
    })?;
    result["seconds"] = json!(clock.elapsed().as_secs_f64());
    Ok(result)
}

/// Index validation only. To audit payloads and the logical digest use verify.
pub fn info(src: impl AsRef<Path>) -> Result<Value> {
    Ok(Reader::open(src.as_ref())?.summary())
}

/// Check all columns, bounds, row permutations, stripe proofs and logical digest.
pub fn verify(src: impl AsRef<Path>) -> Result<Value> {
    let clock = Instant::now();
    let r = Reader::open(src.as_ref())?;
    let sha = r.restore(std::io::sink(), workers())?;
    Ok(
        json!({"version":format!("1.{}",r.version),"pointCount":r.l.h.count,"logicalSha256":sha,"verification":"full","seconds":clock.elapsed().as_secs_f64()}),
    )
}

/// A registered return with both its ordered output position and original
/// scanner address. point_id and valid_ordinal are local to the station.
#[derive(Debug, Clone, Copy)]
pub struct RegisteredReturn {
    pub output_row: u64,
    pub point_id: u32,
    pub valid_ordinal: u32,
    pub row: u32,
    pub column: u32,
    pub before_turn: bool,
    /// Metres. For SCV10 this is a convenience conversion only. Use range_ticks for exact comparisons.
    pub range: f32,
    pub range_ticks: Option<u32>,
    pub scanner_xyz: [f64; 3],
    pub xyz: [f64; 3],
    pub rgb_intensity: [u8; 4],
    pub flags: u8,
}

/// Visit an OPT 1.3 in acquisition order with one decoded stripe in memory.
/// Discard any derived results if the final proof or the callback fails.
pub fn visit_registered(
    src: impl AsRef<Path>,
    mut visit: impl FnMut(&RayStation, RegisteredReturn) -> Result<()>,
) -> Result<Value> {
    let r = Reader::open(src.as_ref())?;
    let models = r
        .models
        .as_ref()
        .ok_or("OPT 1.3 registered source required")?;
    let mut order = SourceOrder::new(&r.index.rays)?;
    let mut stations = [None; 257];
    for station in &r.index.rays {
        stations[station.id as usize] = Some(station);
    }
    let mut sha = Sha256::new();
    sha.update(r.index.header.as_bytes());
    for stripe in &r.index.stripes {
        let (data, tags) = r.ray_data(stripe)?;
        if let Some(expected) = &stripe.proof {
            if *expected != hex(Sha256::digest(&data)) {
                return Err("OPT stripe digest mismatch".into());
            }
        }
        sha.update(&data);
        for (j, (b, tag)) in data.chunks_exact(39).zip(tags).enumerate() {
            let id = u16::from_le_bytes(b[28..30].try_into().unwrap());
            let row = u32::from_le_bytes(b[30..34].try_into().unwrap());
            let column = u32::from_le_bytes(b[34..38].try_into().unwrap());
            let valid_ordinal = (tag >> 32) as u32;
            let point_id = order.next(id, row, column, valid_ordinal)?;
            let (scanner_xyz, range_ticks) = models.measurement(id, row, column, tag as u32)?;
            let range = range_ticks.map_or_else(
                || f32::from_bits((tag as u32) & 0x7fffffff),
                |v| (v as f64 * 0.0001) as f32,
            );
            visit(
                stations[id as usize].ok_or("OPT missing station")?,
                RegisteredReturn {
                    output_row: stripe.first + j as u64,
                    point_id,
                    valid_ordinal,
                    row,
                    column,
                    before_turn: range_ticks.is_none() && tag as u32 >> 31 != 0,
                    range_ticks,
                    range,
                    scanner_xyz,
                    xyz: ray::xyz(b),
                    rgb_intensity: b[24..28].try_into().unwrap(),
                    flags: b[38],
                },
            )?;
        }
    }
    let digest = hex(sha.finalize());
    if digest != r.index.sha256 {
        return Err("OPT source digest mismatch".into());
    }
    Ok(json!({"pointCount":r.l.h.count,"stations":r.index.rays.len(),"logicalSha256":digest}))
}

/// Count points in inclusive XYZ bounds and return up to 32 source row examples.
/// Reads only the candidate blocks and requested columns.
pub fn query(src: impl AsRef<Path>, lo: [f64; 3], hi: [f64; 3]) -> Result<Value> {
    Reader::open(src.as_ref())?.query(Bounds { lo, hi })
}
