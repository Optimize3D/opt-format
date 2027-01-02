//! Source identity, region semantics and failure paths of registered archives.
mod common;
use common::*;
use opt_codec::{SpatialIndex, decode, encode, encode_registered, query, verify, visit_registered};
use sha2::{Digest, Sha256};
use std::fs;

#[test]
fn source_identity_is_station_local_and_bit_exact() {
    let t = Temp::new();
    let per = 32_773;
    let mut expected = header(per * 2).into_bytes();
    let mut rows = Vec::new();
    for id in [6, 2] {
        for i in 0..per {
            let r = record(id, i);
            expected.extend_from_slice(&r.0);
            rows.push(r)
        }
    }
    let result = encode_registered(
        &t.report(),
        &t.archive(),
        header(per * 2).as_bytes(),
        vec![station(2), station(6)],
        |emit| {
            for &(raw, range, before, ordinal) in &rows {
                emit(raw, range, before, ordinal)?;
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(result["version"], "1.3");
    assert_eq!(result["blocks"], 3);
    assert_eq!(
        verify(t.archive()).unwrap()["logicalSha256"],
        result["logicalSha256"]
    );
    let mut visited = 0;
    let proof = visit_registered(t.archive(), |s, p| {
        assert_eq!(p.output_row, visited as u64);
        assert_eq!(s.id, if visited < per { 6 } else { 2 });
        assert_eq!(s.uid, format!("station-{}", s.id));
        assert_eq!(
            s.pose.map(f64::to_bits),
            station(s.id).pose.map(f64::to_bits)
        );
        let i = visited % per;
        assert_eq!(p.point_id, i * 3 + 5);
        assert_eq!(p.row * 1024 + p.column, p.point_id);
        let (raw, range, before, ordinal) = rows[visited as usize];
        assert_eq!(p.valid_ordinal as u64, ordinal);
        assert_eq!(p.before_turn, before);
        assert_eq!(p.range.to_bits(), range.to_bits());
        assert_eq!(p.flags, raw[38]);
        assert_eq!(&p.rgb_intensity, &raw[24..28]);
        for (j, v) in p.xyz.iter().enumerate() {
            assert_eq!(v.to_le_bytes(), raw[j * 8..j * 8 + 8])
        }
        let [a, b, c, d] = s.raster;
        let (sa, ca) = (a + (p.row as f64 / s.rows as f64 - 0.5) * b)
            .to_radians()
            .sin_cos();
        let (se, ce) = (c + p.column as f64 * d).to_radians().sin_cos();
        let r = range as f64;
        assert_eq!(
            p.scanner_xyz.map(f64::to_bits),
            [r * ce * sa, r * ce * ca, r * se].map(f64::to_bits)
        );
        visited += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(visited, per * 2);
    assert_eq!(proof["logicalSha256"], result["logicalSha256"]);
    let sample = query(t.archive(), [0.124, -99., -99.], [0.126, 99., 99.]).unwrap();
    assert_eq!(sample["matches"], 2);
    let mut keys = vec![];
    for ex in sample["examples"].as_array().unwrap() {
        assert_eq!(ex["source"]["pointId"], "8");
        assert_eq!(ex["source"]["validOrdinal"], "4");
        assert_eq!(ex["source"]["rangeBits"], record(6, 1).1.to_bits());
        keys.push(ex["source"]["stationNumber"].as_u64().unwrap());
    }
    keys.sort_unstable();
    assert_eq!(keys, [2, 6]);
    let ply = t.0.join("read.ply");
    decode(t.archive(), &ply).unwrap();
    assert_eq!(fs::read(&ply).unwrap(), expected);
    let legacy = t.0.join("old.opt");
    assert_eq!(encode(&ply, &legacy).unwrap()["version"], "1.2");
    let old = opt_codec::info(&legacy).unwrap();
    assert_eq!(old["rowMapStorage"], "column");
    assert_eq!(old["lodIndex"]["blocks"], old["blocks"]);
    assert!(visit_registered(&legacy, |_, _| Ok(())).is_err());
    let out = t.0.join("recovered.ply");
    decode(&legacy, &out).unwrap();
    assert_eq!(fs::read(out).unwrap(), expected);
}

fn indoor(id: u16, cols: u32) -> opt_codec::RayStation {
    let span = std::f64::consts::PI * 5. / 3.;
    let job = "1c".repeat(32);
    let uid = format!("scanner-{id}");
    let hash = Sha256::digest(format!("{job}{uid}"))
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    opt_codec::RayStation::scv10(
        id,
        uid,
        job,
        hash,
        3500,
        cols,
        &[
            [1.6, span, 1.3e-7, span / cols as f64],
            [3.2, span, 1.3e-7, span / cols as f64],
        ],
        station(id).pose,
    )
    .unwrap()
}

// Cross a ring boundary, include both extremes of the native tick field and
// force nonzero, signed, per-axis local corrections in the highest tag bits.
fn indoor_sample(cols: u32, i: u32) -> ([u8; 39], u32, [f64; 3], u64) {
    let (mut row, _, _, _) = record(6, i);
    let ordinal = [2, 4, 5][i as usize];
    if i == 2 {
        row[16..24].copy_from_slice(&1f64.to_le_bytes());
    }
    let (ring, col, ticks, ulps) = match i {
        0 => (0u32, 4u32, 1, [-6i64, 6, -4]),
        1 => (0, cols - 1, 1_454_127, [0, 0, 0]),
        _ => (1, 0, 2_700_000, [6, -6, 4]),
    };
    row[30..34].copy_from_slice(&ring.to_le_bytes());
    row[34..38].copy_from_slice(&col.to_le_bytes());
    let pi = std::f64::consts::PI;
    let span = pi * 5. / 3.;
    let (sh, ch) = libm::sincos(1.6 * (1 + ring) as f64 + 1.3e-7 * col as f64);
    let (s, c) = libm::sincos(col as f64 * (span / cols as f64) + (span - 2.5 * pi));
    let r = ticks as f64 * 0.0001;
    let xyz = [-sh * (r * s), -ch * (r * s), r * c];
    let local =
        std::array::from_fn(|j| f64::from_bits(xyz[j].to_bits().wrapping_add_signed(ulps[j])));
    (row, ticks, local, ordinal)
}

#[test]
fn scv10_ticks_corrections_and_sparse_source_addresses_are_exact() {
    for cols in [2083, 8333] {
        let t = Temp::new();
        let h = header(3);
        let mut expected = h.clone().into_bytes();
        opt_codec::encode_scv10(
            &t.report(),
            &t.archive(),
            h.as_bytes(),
            vec![indoor(6, cols)],
            |emit| {
                for i in 0..3 {
                    let (row, ticks, local, ordinal) = indoor_sample(cols, i);
                    expected.extend_from_slice(&row);
                    emit(row, ticks, local, ordinal)?;
                }
                Ok(())
            },
        )
        .unwrap();
        let info = opt_codec::info(t.archive()).unwrap();
        assert_eq!(info["rayMode"], 9);
        let index = SpatialIndex::open(t.archive()).unwrap();
        let leaf = index.leaves().next().unwrap();
        assert_eq!(leaf.count, 3);
        assert_eq!(leaf.surface_rows, Some(2));
        let heights: Vec<_> = index
            .points(0, 0)
            .unwrap()
            .iter()
            .map(|p| p.xyz[2])
            .collect();
        assert_eq!(heights, [-8., -7., 1.]);
        let exact = index.registered_points(0, 0).unwrap();
        for (n, entry) in exact.iter().enumerate() {
            let (row, ticks, local, ordinal) = indoor_sample(cols, n as u32);
            assert_eq!(entry.station_id, 6);
            let p = entry.measurement;
            assert_eq!(p.output_row, n as u64);
            assert_eq!(p.range_ticks, Some(ticks));
            assert_eq!(p.valid_ordinal as u64, ordinal);
            assert_eq!(p.scanner_xyz.map(f64::to_bits), local.map(f64::to_bits));
            assert_eq!(&p.rgb_intensity, &row[24..28]);
            assert_eq!(p.flags, row[38]);
        }
        let verified = verify(t.archive()).unwrap();
        let mut n = 0;
        let proof = visit_registered(t.archive(), |s, p| {
            let (row, ticks, local, ordinal) = indoor_sample(cols, n);
            assert_eq!(s.id, 6);
            assert_eq!(s.cols, cols);
            assert_eq!(p.point_id, [4, cols - 1, cols][n as usize]);
            assert_eq!(p.row * cols + p.column, p.point_id);
            assert_eq!(p.output_row, n as u64);
            assert_eq!(p.valid_ordinal as u64, ordinal);
            assert_eq!(p.range_ticks, Some(ticks));
            assert_eq!(p.scanner_xyz.map(f64::to_bits), local.map(f64::to_bits));
            assert_eq!(p.flags, row[38]);
            assert_eq!(&p.rgb_intensity, &row[24..28]);
            n += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 3);
        assert_eq!(proof["logicalSha256"], verified["logicalSha256"]);
        let sample = query(t.archive(), [0.249, -99., -99.], [0.251, 99., 99.]).unwrap();
        assert_eq!(sample["matches"], 1);
        let found = &sample["examples"][0]["source"];
        assert_eq!(found["scanner"], "RTC700");
        assert_eq!(found["rangeTicks"], 2_700_000);
        assert_eq!(found["rowIndex"], 1);
        assert_eq!(found["columnIndex"], 0);
        assert_eq!(found["pointId"], cols.to_string());
        assert!(found.get("rangeBits").is_none());
        let ply = t.0.join("indoor.ply");
        decode(t.archive(), &ply).unwrap();
        assert_eq!(fs::read(ply).unwrap(), expected);
    }
}

#[test]
fn scv10_never_truncates_unrepresentable_input_or_publishes_partial_output() {
    for case in 0..12 {
        let t = Temp::new();
        let mut stations = vec![indoor(6, 2083)];
        match case {
            0 => stations.push(station(2)),
            1 => stations[0].cols = 2048,
            2 => stations[0].scv10_rings = Some("invalid".into()),
            _ => (),
        }
        let result = opt_codec::encode_scv10(
            &t.report(),
            &t.archive(),
            header(2).as_bytes(),
            stations,
            |emit| {
                let (r, t, l, o) = indoor_sample(2083, 0);
                emit(r, t, l, o)?;
                let (mut row, mut ticks, mut xyz, mut ordinal) = indoor_sample(2083, 1);
                match case {
                    3 => ticks = 0,
                    4 => ticks = 2_700_001,
                    5 => xyz[0] = f64::from_bits(xyz[0].to_bits() + 7),
                    6 => xyz[2] = f64::from_bits(xyz[2].to_bits() - 5),
                    7 => row[34..38].copy_from_slice(&2083u32.to_le_bytes()),
                    8 => row[30..34].copy_from_slice(&2u32.to_le_bytes()),
                    9 => ordinal = o,
                    10 => return Err("cancelled".to_string()),
                    11 => return emit(r, t, l, o + 1),
                    _ => (),
                }
                emit(row, ticks, xyz, ordinal)
            },
        );
        assert!(result.is_err(), "case {case}");
        assert!(!t.archive().exists());
    }
}

#[test]
fn first_leaf_is_independent_of_later_blocks() {
    let t = Temp::new();
    fixture(&t, 65_547);
    let summary = opt_codec::info(t.archive()).unwrap();
    assert_eq!(summary["rayStations"], 1);
    assert_eq!(summary["rowMapStorage"], "ray-frame");
    assert_eq!(summary["rowMapBytes"], 0);
    assert!(summary["rayFrameBytes"].as_u64().unwrap() > 0);
    assert_eq!(summary["lodIndex"]["blocks"], 3);
    assert_eq!(summary["lodIndex"]["coarseRows"], 0);
    assert_eq!(summary["displayRows"], 65_547u32 - 65_547u32.div_ceil(5));
    let data = fs::read(t.archive()).unwrap();
    let mut changed = data.clone();
    let f = data.len() - 48;
    let len = u64::from_le_bytes(data[f + 32..f + 40].try_into().unwrap()) as usize;
    let mut index: serde_json::Value = serde_json::from_slice(&data[f - len..f]).unwrap();
    let pos = index["stripes"][0]["blocks"][1]["offset"].as_u64().unwrap() as usize;
    changed[pos] ^= 1;
    fs::write(t.archive(), changed).unwrap();
    let view = SpatialIndex::open(t.archive()).unwrap();
    assert_eq!(view.points(0, 0).unwrap().len(), 32768);
    assert!(view.points(0, 1).is_err());
    assert!(verify(t.archive()).is_err());
    let dst = t.0.join("partial.ply");
    assert!(decode(t.archive(), &dst).is_err());
    assert!(!dst.exists());
    // A matching directory checksum alone must not satisfy a stripe proof.
    let replace_directory = |json: &serde_json::Value| {
        let bytes = serde_json::to_vec(json).unwrap();
        let mut forged = data[..f - len].to_vec();
        forged.extend(&bytes);
        forged.extend(Sha256::digest(&bytes));
        forged.extend((bytes.len() as u64).to_le_bytes());
        forged.extend(&data[f + 40..]);
        fs::write(t.archive(), forged).unwrap();
    };
    let mut invalid = index.clone();
    invalid["stripes"][0]["blocks"][0]["display_rows"] = serde_json::json!(0);
    replace_directory(&invalid);
    assert!(verify(t.archive()).unwrap_err().contains("display count"));
    index["stripes"][0]["ray_proof"] = serde_json::json!("00".repeat(32));
    replace_directory(&index);
    assert!(verify(t.archive()).is_err());
    assert!(visit_registered(t.archive(), |_, _| Ok(())).is_err());
}

#[test]
fn invalid_readings_order_and_cancel_never_publish() {
    for case in 0..10 {
        let t = Temp::new();
        let r = encode_registered(
            &t.report(),
            &t.archive(),
            header(2).as_bytes(),
            vec![station(6)],
            |emit| {
                let (a, d, t, o) = record(6, 0);
                emit(a, d, t, o)?;
                let (mut b, range, h, n) = record(6, 1);
                match case {
                    0 => Ok(()),
                    1 => Err("cancelled".to_string()),
                    2 => emit(a, d, t, o + 1),
                    3 => emit(b, range, h, o),
                    4 => emit(b, f32::NAN, h, n),
                    5 => emit(b, 0., h, n),
                    6 => emit(b, range, h, u64::MAX),
                    7 => {
                        b[..8].copy_from_slice(&f64::INFINITY.to_le_bytes());
                        emit(b, range, h, n)
                    }
                    8 => {
                        emit(b, range, h, n)?;
                        emit(b, range, h, n)
                    }
                    _ => {
                        b[28] = 7;
                        emit(b, range, h, n)
                    }
                }
            },
        );
        assert!(r.is_err(), "case {case}");
        assert!(!t.archive().exists());
    }
    let t = Temp::new();
    fixture(&t, 33);
    let old = fs::read(t.archive()).unwrap();
    let r = encode_registered(
        &t.report(),
        &t.archive(),
        header(1).as_bytes(),
        vec![station(6)],
        |emit| {
            let (a, d, t, o) = record(6, 0);
            emit(a, d, t, o)
        },
    );
    assert!(r.is_err());
    assert_eq!(old, fs::read(t.archive()).unwrap());
}
