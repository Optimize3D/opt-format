//! Rebuild common single-scanner blocks directly into their original slots.
//! Matching a schema alone is insufficient: validate each prediction rule,
//! column representation and all raw words. Other layouts use read_stripe.
use super::*;

struct Transform {
    scale: Option<Xyz>,
    matrix: [(Xyz, f64); 3],
}
impl Transform {
    fn matching(rules: &[Option<Rule>], first: usize, base: usize, scaled: bool) -> Option<Self> {
        let mut matrix = [([0.; 3], 0.); 3];
        let mut scale = None;
        for (i, row) in matrix.iter_mut().enumerate() {
            let Rule::Affine {
                src,
                scale: factor,
                weights,
                offset,
            } = rules[first + i].as_ref()?
            else {
                return None;
            };
            if *src != [base, base + 1, base + 2]
                || factor.is_some() != scaled
                || (i > 0
                    && factor.map(|f| f.map(f64::to_bits))
                        != scale.map(|f: Xyz| f.map(f64::to_bits)))
            {
                return None;
            }
            scale = *factor;
            *row = (*weights, *offset);
        }
        Some(Self { scale, matrix })
    }
    #[inline(always)]
    fn apply(&self, p: Xyz) -> Xyz {
        self.matrix
            .map(|(w, d)| p[0] * w[0] + p[1] * w[1] + p[2] * w[2] + d)
    }
}
struct Schema {
    xyz: Transform,
    normals: Transform,
}
impl Schema {
    fn matching(r: &Reader, s: &Stripe) -> Option<Self> {
        let rules = &r.index.rules;
        if ![8, 10].iter().all(|&k| matches!(rules[k], Some(Rule::Row)))
            || ![(3, 21), (4, 22), (5, 23), (7, 20)]
                .iter()
                .all(|&(i, j)| matches!(rules[i],Some(Rule::Copy(k)) if k==j))
            || !s.blocks.iter().all(|b| {
                let c = &b.columns;
                b.model.is_none()
                    && [1, 2, 3, 4, 5, 6, 8, 9, 11, 15, 16, 17]
                        .iter()
                        .all(|&i: &usize| c[i].mode == 5)
                    && [7, 10, 12, 13, 14].iter().all(|&i: &usize| c[i].mode == 0)
                    && c[18..25].iter().all(|v| v.mode <= 4)
                    && (c[25].mode == 6 || c[25..].iter().all(|v| v.mode <= 4))
            })
        {
            return None;
        }
        Some(Self {
            xyz: Transform::matching(rules, 0, 17, true)?,
            normals: Transform::matching(rules, 14, 24, false)?,
        })
    }
}

impl Reader {
    // Called only after bootstrap::scan_layout. Fall back for any unknown mode.
    pub(super) fn scan_stripe(&self, s: &Stripe, raw: &mut Vec<u8>) -> Result<()> {
        let Some(schema) = Schema::matching(self, s) else {
            *raw = Vec::new();
            *raw = self.read_stripe(s)?;
            return Ok(());
        };
        // The validated block counts plus the permutation check below ensure
        // each row is fully overwritten exactly once, including the last stripe.
        raw.resize(s.n * 120, 0);
        let mut seen = vec![false; s.n];
        let mut dec = zstd::bulk::Decompressor::new().map_err(io)?;
        let mut packed = Vec::new();
        let scale = schema.xyz.scale.unwrap();
        for b in &s.blocks {
            packed.resize(b.columns.iter().map(|c| c.bytes as usize).sum(), 0);
            self.source.read_exact_at(b.offset, &mut packed)?;
            let mut start = 0;
            let bytes: [&[u8]; 28] = std::array::from_fn(|i| {
                let end = start + b.columns[i].bytes as usize;
                let part = &packed[start..end];
                start = end;
                part
            });
            for i in [7, 10, 12, 13, 14] {
                if crc32c::crc32c(bytes[i]) != b.columns[i].crc {
                    return Err("OPT damaged attribute".into());
                }
            }
            let mut unpack = |i: usize| b.columns[i].unpack(bytes[i], b.n, 4, &mut dec);
            let map = unpack(0)?;
            let [x, y, z, intensity, red, green, blue] = [
                unpack(18)?,
                unpack(19)?,
                unpack(20)?,
                unpack(21)?,
                unpack(22)?,
                unpack(23)?,
                unpack(24)?,
            ];
            let vectors = if b.columns[25].mode == 6 {
                None
            } else {
                Some([unpack(25)?, unpack(26)?, unpack(27)?])
            };
            let table = if vectors.is_none() {
                if crc32c::crc32c(bytes[25]) != b.columns[25].crc {
                    return Err("OPT damaged vector block".into());
                }
                palette::decode(bytes[25], b.n, &mut dec)?
            } else {
                Vec::new()
            };
            let patch = if let Some(p) = &b.patch {
                let mut data = vec![0; p.column.bytes as usize];
                self.source.read_exact_at(p.offset, &mut data)?;
                Some(p.column.unpack(&data, b.n, 4, &mut dec)?)
            } else {
                None
            };
            let mut check = Bounds::empty();
            for (i, &slot) in map.iter().enumerate() {
                let j = slot as usize;
                if j >= s.n || std::mem::replace(&mut seen[j], true) {
                    return Err("OPT duplicate or invalid original row".into());
                }
                let ordinal = ((s.first + slot) as u32).to_le_bytes();
                let p = [x[i] as u32, y[i] as u32, z[i] as u32];
                let pos = schema
                    .xyz
                    .apply(std::array::from_fn(|a| p[a] as i32 as f64 * scale[a]));
                if !b.bounds.contains(pos) {
                    return Err("OPT coordinate outside index".into());
                }
                check.add(pos);
                let bits = if let Some(v) = &vectors {
                    v.each_ref().map(|a| a[i] as u32)
                } else {
                    let a = palette::row(&table, b.n, i)?;
                    std::array::from_fn(|k| {
                        u32::from_le_bytes(a[k * 4..k * 4 + 4].try_into().unwrap())
                    })
                };
                let normals = schema.normals.apply(bits.map(|v| f32::from_bits(v) as f64));
                let row = &mut raw[j * 120..j * 120 + 120];
                for a in 0..3 {
                    row[8 * a..8 * a + 8].copy_from_slice(&pos[a].to_le_bytes());
                    row[56 + 8 * a..64 + 8 * a].copy_from_slice(&normals[a].to_le_bytes());
                    row[80 + 4 * a..84 + 4 * a].copy_from_slice(&p[a].to_le_bytes());
                    row[108 + 4 * a..112 + 4 * a].copy_from_slice(&bits[a].to_le_bytes());
                }
                row[24..28].copy_from_slice(&[
                    red[i] as u8,
                    green[i] as u8,
                    blue[i] as u8,
                    bytes[7][0],
                ]);
                row[28..32].copy_from_slice(&(intensity[i] as u32).to_le_bytes());
                row[32..36].copy_from_slice(&ordinal);
                row[36..40].copy_from_slice(bytes[10]);
                row[40..44].copy_from_slice(&ordinal);
                row[44..48].copy_from_slice(bytes[12]);
                if let Some(labels) = &patch {
                    row[48..52].copy_from_slice(&(labels[i] as u32).to_le_bytes())
                } else {
                    row[48..52].copy_from_slice(bytes[13])
                }
                row[52..56].copy_from_slice(bytes[14]);
                for (k, v) in [intensity[i], red[i], green[i], blue[i]]
                    .into_iter()
                    .enumerate()
                {
                    row[92 + 4 * k..96 + 4 * k].copy_from_slice(&(v as u32).to_le_bytes());
                }
            }
            if check != b.bounds {
                return Err("OPT block bounds mismatch".into());
            }
        }
        Ok(())
    }
}
