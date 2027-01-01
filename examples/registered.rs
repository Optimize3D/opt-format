//! Synthetic examples for both registered profiles.
use opt_codec::RayStation;
use sha2::{Digest, Sha256};
fn header(n: u32) -> String {
    format!(
        "ply\nformat binary_little_endian 1.0\ncomment coordinate_unit m\nelement vertex {n}\nproperty double x\nproperty double y\nproperty double z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar intensity\nproperty ushort station_id\nproperty uint row_index\nproperty uint column_index\nproperty uchar rtc360_flags\nend_header\n"
    )
}
fn station(id: u16) -> RayStation {
    RayStation {
        scv10_rings: None,
        id,
        job: "test-scene".to_string(),
        uid: format!("station-{id}"),
        source_key: "79".repeat(32),
        returns: 2_000_000,
        rows: 4096,
        cols: 1024,
        raster: [
            33.932406513438016,
            360.,
            -41.00000000000001,
            0.12345678901234567,
        ],
        axis: [0., 1.],
        reflection: [1., 0.],
        clockwise: true,
        params: Some([0.00321234987654321, -1e-7, 0., 0.001, 0.0003, 0.0003]),
        pose: [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0.125, 3.1, 0.3, 1.,
        ],
    }
}
// The scanner grid is sparse. The output contains only every second
// valid return and the local ordinals do not start at zero.
fn record(id: u16, i: u32) -> ([u8; 39], f32, bool, u64) {
    let pix = 3 * i + 5;
    let mut row = [0u8; 39];
    // A rippled, tilted torus on a 256 x 256 grid. All addresses and
    // observations are artificial. Include signed zero and a subnormal.
    let tau = std::f64::consts::TAU;
    let a = (i % 256) as f64 * (tau / 256.);
    let v = (i / 256) as f64 * (tau / 256.);
    let (sin, cos) = libm::sincos(a);
    let (sv, cv) = libm::sincos(v);
    let radius = 0.58 + 0.11 * libm::cos(7. * a);
    let x = if i == 0 {
        -0.0
    } else {
        (2. + radius * cv) * cos
    };
    let y = if i == 0 {
        f64::from_bits(1)
    } else {
        (2. + radius * cv) * sin
    };
    let z = radius * sv + 0.4 * libm::sin(3. * a);
    for (buf, v) in row[..24].chunks_mut(8).zip([x, y, z]) {
        buf.copy_from_slice(&v.to_le_bytes())
    }
    row[24..28].copy_from_slice(&[i as u8, 0, (i / 256) as u8, 255 - (i as u8)]);
    row[28..30].copy_from_slice(&id.to_le_bytes());
    row[30..34].copy_from_slice(&(pix / 1024).to_le_bytes());
    row[34..38].copy_from_slice(&(pix % 1024).to_le_bytes());
    row[38] = if i % 5 == 0 { 1 } else { 5 };
    (
        row,
        f32::from_bits(0x40500001 + i % 4096),
        i % 2 == 0,
        (2 * i + 2) as u64,
    )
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

fn main() -> Result<(), String> {
    let dir = std::path::PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("Pass an existing output folder")?,
    );
    let anchor = std::path::Path::new("examples/registered.rs");
    let raster = dir.join("raster.opt");
    let rings = dir.join("rings.opt");
    let n = 65_547u32;
    let a = opt_codec::encode_registered(
        anchor,
        &raster,
        header(n).as_bytes(),
        vec![station(2)],
        |emit| {
            for i in 0..n {
                let (bytes, r, turn, ordinal) = record(2, i);
                emit(bytes, r, turn, ordinal)?;
            }
            Ok(())
        },
    )?;
    let b = opt_codec::encode_scv10(
        anchor,
        &rings,
        header(3).as_bytes(),
        vec![indoor(6, 2083)],
        |emit| {
            for i in 0..3 {
                let (bytes, ticks, local, ordinal) = indoor_sample(2083, i);
                emit(bytes, ticks, local, ordinal)?;
            }
            Ok(())
        },
    )?;
    for (path, receipt) in [(&raster, a), (&rings, b)] {
        let mut n = 0;
        let proof = opt_codec::visit_registered(path, |s, p| {
            let i = u32::try_from(p.output_row).map_err(|e| e.to_string())?;
            if s.id == 2 {
                let (row, r, before, ordinal) = record(2, i);
                assert_eq!(p.range.to_bits(), r.to_bits());
                assert_eq!(p.before_turn, before);
                check_row(&row, &p, ordinal);
            } else {
                assert_eq!(s.id, 6);
                let (row, t, xyz, ordinal) = indoor_sample(2083, i);
                assert_eq!(p.range_ticks, Some(t));
                assert_eq!(xyz.map(f64::to_bits), p.scanner_xyz.map(f64::to_bits));
                check_row(&row, &p, ordinal);
            }
            n += 1;
            Ok(())
        })?;
        assert_eq!(proof["logicalSha256"], receipt["logicalSha256"]);
        assert_eq!(n, receipt["pointCount"].as_u64().unwrap());
        println!(
            "{}: {n} verified",
            path.file_name().unwrap().to_string_lossy()
        );
    }
    Ok(())
}
fn check_row(row: &[u8; 39], p: &opt_codec::RegisteredReturn, ordinal: u64) {
    assert_eq!(p.valid_ordinal as u64, ordinal);
    assert_eq!(p.row.to_le_bytes(), row[30..34]);
    assert_eq!(p.column.to_le_bytes(), row[34..38]);
    assert_eq!(p.rgb_intensity, row[24..28]);
    assert_eq!(p.flags, row[38]);
    for (x, b) in p.xyz.iter().zip(row[..24].chunks_exact(8)) {
        assert_eq!(x.to_le_bytes(), b);
    }
}
