//! A bounded ring of stripe workers. Keep byte order, file positions and SHA
//! updates deterministic. A slow disk cannot build an unbounded output queue.
use super::*;
use sha2::digest::common::hazmat::SerializableState;

pub(super) fn ordered<I: Send, O: Send>(
    jobs: usize,
    lanes: usize,
    mut input: impl FnMut(usize) -> Result<I>,
    work: impl Fn(I) -> Result<O> + Sync,
    mut output: impl FnMut(usize, O) -> Result<()>,
) -> Result<()> {
    let n = lanes.min(jobs);
    if n <= 1 {
        for i in 0..jobs {
            output(i, work(input(i)?)?)?
        }
        return Ok(());
    }
    thread::scope(|scope| {
        let mut pool = Vec::new();
        for _ in 0..n {
            let (send, rx) = std::sync::mpsc::sync_channel(0);
            let (tx, recv) = std::sync::mpsc::sync_channel(0);
            let work = &work;
            scope.spawn(move || {
                while let Ok(job) = rx.recv() {
                    if tx.send(work(job)).is_err() {
                        break;
                    }
                }
            });
            pool.push((send, recv));
        }
        for i in 0..jobs + n {
            let (tx, rx) = &pool[i % n];
            if i >= n {
                let result = rx.recv().map_err(|_| "stripe worker stopped")??;
                output(i - n, result)?;
            }
            if i < jobs {
                tx.send(input(i)?)
                    .map_err(|_| "stripe worker unavailable")?
            }
        }
        Ok(())
    })
}

struct Packed {
    stripe: Stripe,
    bytes: Vec<u8>,
    samples: preview::Samples,
}

// A stripe has at most 2^20 rows. Sort the 44 high Morton bits with
// the row number as a single machine word. Only equal prefixes need the
// 19 remaining bits. This is an exact (Morton, row) sort, including ties.
fn spatial_rows(raw: &[u8], bounds: Bounds) -> Result<Vec<u64>> {
    const ROW_BITS: u32 = 20;
    const MASK: u64 = (1 << ROW_BITS) - 1;
    const _: () = assert!(MAX_ROWS == 1 << ROW_BITS);
    let n = raw.len() / ray::ROW;
    let mut order = Vec::with_capacity(n);
    let mut low = Vec::with_capacity(n);
    for (id, row) in raw.chunks_exact(ray::ROW).enumerate() {
        let k = key(ray::xyz(row), bounds.lo, bounds.hi)?;
        order.push(((k >> 19) << ROW_BITS) | id as u64);
        low.push(k as u32 & 0x7ffff);
    }
    order.sort_unstable();
    let mut start = 0;
    while start < n {
        let mut end = start + 1;
        while end < n && (order[start] ^ order[end]) <= MASK {
            end += 1;
        }
        if end - start > 1 {
            order[start..end].sort_unstable_by_key(|&v| {
                let id = v & MASK;
                ((low[id as usize] as u64) << ROW_BITS) | id
            });
        }
        start = end;
    }
    for val in &mut order {
        *val &= MASK;
    }
    Ok(order)
}

// After sampling the spatial ranks, one byte per source row suffices
// to restore acquisition order within each independent spatial block.
fn ray_rows(raw: &[u8], bounds: Bounds, split: usize, leaf: usize) -> Result<Vec<u64>> {
    let mut order = spatial_rows(raw, bounds)?;
    let n = order.len();
    let mut membership = vec![0u8; n];
    let mut ends: Vec<usize> = (0..split)
        .step_by(leaf)
        .chain((split..n).step_by(leaf))
        .collect();
    if ends.len() > 256 {
        return Err("OPT stripe exceeds leaf directory".into());
    }
    let mut coarse = 0;
    let first = split.div_ceil(leaf);
    for (rank, &idx) in order.iter().enumerate() {
        let bucket = if split > 0 && rank % 8 == 4 {
            coarse += 1;
            (coarse - 1) / leaf
        } else {
            first + (rank - coarse) / leaf
        };
        membership[idx as usize] = bucket as u8;
    }
    for (id, b) in membership.into_iter().enumerate() {
        let pos = &mut ends[b as usize];
        order[*pos] = id as u64;
        *pos += 1;
    }
    Ok(order)
}

fn pack(
    l: &Layout,
    raw: Vec<u8>,
    first: u64,
    rules: &[Option<Rule>],
    leaf: usize,
    rays: Option<(&ray::Models, &[u64])>,
) -> Result<Packed> {
    let n = raw.len() / l.stride;
    let registered = ray::matches(l);
    let position = |row: &[u8]| {
        if registered {
            ray::xyz(row)
        } else {
            l.position(row)
        }
    };
    let mut bounds = Bounds::empty();
    for row in raw.chunks_exact(l.stride) {
        let p = position(row);
        if !p.iter().all(|x| x.is_finite()) {
            return Err("nonfinite XYZ".into());
        }
        bounds.add(p);
    }
    if !bounds.valid() {
        return Err("invalid XYZ bounds".into());
    }
    let mut samples = preview::Samples::default();
    let split = if l.h.count >= 1 << 20 && n >= 8192 {
        (n + 3) / 8
    } else {
        0
    };
    let mut stripe = Stripe {
        ray_proof: rays.map(|(_, tags)| ray::proof(tags)),
        proof: Some(hex(Sha256::digest(&raw))),
        coarse: split.div_ceil(leaf),
        groups: vec![],
        first,
        n,
        blocks: vec![],
    };
    let mut bytes = Vec::new();
    let mut append = |mut b: Block, payload: Vec<u8>| {
        b.offset = bytes.len() as u64;
        bytes.extend(payload);
        stripe.blocks.push(b);
    };
    if let Some((models, tags)) = rays {
        let order = ray_rows(&raw, bounds, split, leaf)?;
        let (coarse, detail) = order.split_at(split);
        let mut enc = zstd::bulk::Compressor::new(1).map_err(io)?;
        for job in coarse.chunks(leaf).chain(detail.chunks(leaf)) {
            let (b, payload) = ray::pack(models, &raw, tags, job, &mut enc)?;
            append(b, payload);
        }
    } else {
        let mut order = Vec::with_capacity(n);
        for (j, row) in raw.chunks_exact(l.stride).enumerate() {
            order.push((key(position(row), bounds.lo, bounds.hi)?, j as u32));
        }
        order.sort_unstable();
        samples.collect(l, &raw, &order, first, bounds);
        if split > 0 {
            let mut reordered = Vec::with_capacity(n);
            reordered.extend(order.iter().skip(4).step_by(8).copied());
            reordered.extend(
                order
                    .iter()
                    .enumerate()
                    .filter_map(|(i, v)| (i % 8 != 4).then_some(*v)),
            );
            order = reordered;
        }
        let (coarse, detail) = order.split_at_mut(split);
        for job in coarse.chunks_mut(leaf).chain(detail.chunks_mut(leaf)) {
            if registered {
                job.sort_unstable_by_key(|v| v.1)
            }
            let (b, payload) = pack_block(l, &raw, job, first, rules, true)?;
            append(b, payload);
        }
    }
    stripe.groups = group_bounds(&stripe.blocks);
    Ok(Packed {
        stripe,
        bytes,
        samples,
    })
}

pub(super) fn compress(
    l: &Layout,
    input: &mut (impl Read + Send),
    w: &mut impl Write,
    hash: &mut Sha256,
    idx: &mut Index,
    threads: usize,
    tags: Option<RayFrames>,
) -> Result<(u64, usize)> {
    let models = tags
        .as_ref()
        .map(|_| ray::Models::new(l, &idx.rays, &idx.axis_corrections))
        .transpose()?;
    let leaf = 32768;
    let segmented = l.h.count >= 1 << 20 && bootstrap::scan_layout(l);
    let limit = if segmented {
        131072
    } else {
        MAX_ROWS.min(STRIPE_BYTES / l.stride)
    };
    let chunks = l.h.count.div_ceil(limit as u64) as usize;
    let mut offset = 8u64;
    let mut blocks = 0;
    let mut samples = preview::Samples::default();
    let lanes = threads.min(((512 << 20) / (limit * (l.stride + 20))).max(1));
    let rules = &idx.rules;
    // Read exactly one stripe ahead while updating the ordered SHA state.
    thread::scope(|scope| -> Result<()> {
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let reader = scope.spawn(move || -> Result<()> {
            for i in 0..chunks {
                let first = (limit * i) as u64;
                let n = limit.min((l.h.count - first) as usize);
                let (raw, hints) = if let Some(rx) = &tags {
                    let (raw, data) = rx.recv().map_err(|_| "OPT missing ray stripe")?;
                    if data.len() != n || raw.len() != n * l.stride {
                        return Err("OPT incomplete ray stripe".into());
                    }
                    (raw, data)
                } else {
                    let mut raw = vec![0; n * l.stride];
                    input.read_exact(&mut raw).map_err(io)?;
                    (raw, Vec::new())
                };
                if tx.send((first, raw, hints)).is_err() {
                    break;
                }
            }
            Ok(())
        });
        let result = ordered(
            chunks,
            lanes,
            |_| {
                let (first, raw, hints) = rx.recv().map_err(|_| "source reader stopped")?;
                if segmented {
                    idx.continuations.push(hash.serialize().to_vec());
                }
                hash.update(&raw);
                Ok((first, raw, hints))
            },
            |(first, raw, hints)| {
                pack(
                    l,
                    raw,
                    first,
                    rules,
                    leaf,
                    models.as_ref().map(|m| (m, hints.as_slice())),
                )
            },
            |_, mut p| {
                samples.merge(p.samples);
                for b in &mut p.stripe.blocks {
                    b.offset += offset;
                }
                blocks += p.stripe.blocks.len();
                if blocks * (160 + (l.h.properties.len() + 1) * 56) > INDEX_LIMIT {
                    return Err("OPT index budget exceeded".into());
                }
                w.write_all(&p.bytes).map_err(io)?;
                offset += p.bytes.len() as u64;
                idx.stripes.push(p.stripe);
                Ok(())
            },
        );
        drop(rx);
        reader.join().map_err(|_| "source reader stopped")??;
        result
    })?;
    idx.preview = samples.packed();
    Ok((offset, blocks))
}

impl Reader {
    // For 1.2 scanner data, recompute the entire logical SHA in parallel.
    // Each lane verifies the stripe digest AND its two SHA boundaries, with
    // the first state anchored in actual header bytes and the last in SHA-256.
    pub(super) fn check_ply(&self, path: &Path, threads: usize) -> Result<String> {
        self.check_output(path, threads, false)
    }
    pub(super) fn check_output(
        &self,
        path: &Path,
        threads: usize,
        delayed: bool,
    ) -> Result<String> {
        let idx = &self.index;
        if idx.continuations.is_empty() && !delayed {
            return api::digest(path);
        }
        let file = File::open(path).map_err(io)?;
        let size = self.l.size(idx.header.len())?;
        let exact = || -> Result<()> {
            if file.metadata().map_err(io)?.len() != size {
                return Err("PLY length changed".into());
            }
            Ok(())
        };
        exact()?;
        let mut header = vec![0; idx.header.len()];
        read_at(&file, 0, &mut header)?;
        if delayed {
            if header[..8] != [0; 8] {
                return Err("early output signature".into());
            }
            header[..8].copy_from_slice(&idx.header.as_bytes()[..8]);
        }
        if header != idx.header.as_bytes() {
            return Err("PLY header changed".into());
        }
        if idx.continuations.is_empty() {
            let mut f = file.try_clone().map_err(io)?;
            f.seek(SeekFrom::Start(header.len() as u64)).map_err(io)?;
            let mut h = Sha256::new();
            h.update(&header);
            let mut buf = vec![0; 2 << 20];
            loop {
                let n = f.read(&mut buf).map_err(io)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            exact()?;
            return Ok(hex(h.finalize()));
        }
        let max = idx
            .stripes
            .iter()
            .map(|s| s.n * self.l.stride)
            .max()
            .ok_or("no stripes")?;
        let lanes = threads.clamp(1, 6).min(((192 << 20) / max).max(1));
        ordered(
            idx.stripes.len(),
            lanes,
            Ok,
            |i| {
                let s = &idx.stripes[i];
                let mut raw = vec![0; s.n * self.l.stride];
                read_at(
                    &file,
                    idx.header.len() as u64 + s.first * self.l.stride as u64,
                    &mut raw,
                )?;
                idx.verify_segment(i, &raw)
            },
            |_, ()| Ok(()),
        )?;
        exact()?;
        Ok(idx.sha256.clone())
    }

    pub(super) fn restore(&self, dest: impl Write, threads: usize) -> Result<String> {
        self.stream(dest, threads, false)
    }
    pub(super) fn stream(
        &self,
        mut dest: impl Write,
        threads: usize,
        delayed: bool,
    ) -> Result<String> {
        let index = &self.index;
        let scan = bootstrap::scan_layout(&self.l);
        let checkpoints = !index.continuations.is_empty();
        let mut sha = Sha256::new();
        sha.update(index.header.as_bytes());
        if delayed {
            dest.write_all(&[0; 8]).map_err(io)?;
            dest.write_all(&index.header.as_bytes()[8..]).map_err(io)?;
        } else {
            dest.write_all(index.header.as_bytes()).map_err(io)?;
        }
        let max = index
            .stripes
            .iter()
            .map(|s| s.n * self.l.stride)
            .max()
            .ok_or("no stripes")?;
        let lanes = threads.min(((480 << 20) / max).max(1));
        ordered(
            index.stripes.len(),
            lanes,
            Ok,
            |i| {
                let stripe = &index.stripes[i];
                let mut raw = vec![];
                if scan {
                    self.scan_stripe(stripe, &mut raw)?
                } else {
                    raw = self.read_stripe(stripe)?
                }
                if checkpoints {
                    index.verify_segment(i, &raw)?
                } else if let Some(d) = &stripe.proof
                    && *d != hex(Sha256::digest(&raw))
                {
                    return Err("OPT stripe SHA-256 mismatch".into());
                }
                Ok(raw)
            },
            |_, raw| {
                if !checkpoints {
                    sha.update(&raw)
                }
                dest.write_all(&raw).map_err(io)
            },
        )?;
        dest.flush().map_err(io)?;
        if checkpoints {
            return Ok(index.sha256.clone());
        }
        let d = hex(sha.finalize());
        if index.stripe_root.is_none() && d != index.sha256 {
            return Err("logical SHA-256 mismatch".into());
        }
        Ok(d)
    }
}

#[cfg(test)]
mod spatial_tests {
    use super::*;
    #[test]
    fn packed_key_matches_full_morton_order_and_tie_breaks() {
        let mut raw = vec![];
        let mut expected = vec![];
        let bounds = Bounds {
            lo: [0.; 3],
            hi: [1.; 3],
        };
        for j in 0..32_799u32 {
            let v = (j.wrapping_mul(271829) % 2_097_152) as f64 / 2_097_152.;
            let point = match j % 4 {
                0 => [v, v, v],
                1 => [0.5, 0.5, v / 131_072.],
                2 => [0.5, 0.5, 0.5],
                _ => [v, 1., 1. - v],
            };
            expected.push((key(point, bounds.lo, bounds.hi).unwrap(), j as u64));
            for x in point {
                raw.extend(x.to_le_bytes())
            }
            raw.extend([0; 15]);
        }
        expected.sort_unstable();
        let actual = spatial_rows(&raw, bounds).unwrap();
        assert!(actual.iter().eq(expected.iter().map(|a| &a.1)));
        let coarse = (expected.len() + 3) / 8;
        let order = ray_rows(&raw, bounds, coarse, 1024).unwrap();
        let (a, b) = order.split_at(coarse);
        for (offset, part) in [a, b].into_iter().enumerate() {
            let mut rows: Vec<_> = expected
                .iter()
                .enumerate()
                .filter(|(i, _)| (*i % 8 == 4) == (offset == 0))
                .map(|(_, key)| key.1)
                .collect();
            for block in rows.chunks_mut(1024) {
                block.sort_unstable();
            }
            assert_eq!(part, rows);
        }
    }
}
