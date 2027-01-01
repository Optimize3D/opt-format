use opt_codec::RayStation;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Temp(pub PathBuf);
impl Temp {
    pub fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "opt13-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        fs::write(p.join("input.json"), "{}").unwrap();
        Self(p)
    }
    pub fn report(&self) -> PathBuf {
        self.0.join("input.json")
    }
    pub fn archive(&self) -> PathBuf {
        self.0.join("site.opt")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn header(n: u32) -> String {
    format!(
        "ply\nformat binary_little_endian 1.0\ncomment coordinate_unit m\nelement vertex {n}\nproperty double x\nproperty double y\nproperty double z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar intensity\nproperty ushort station_id\nproperty uint row_index\nproperty uint column_index\nproperty uchar rtc360_flags\nend_header\n"
    )
}
pub fn station(id: u16) -> RayStation {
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
            1.,
            0.,
            0.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            0.,
            1.,
            0.,
            810000.123456789,
            3.1,
            0.3,
            1.,
        ],
    }
}
// The scanner grid is sparse. The output contains only every second
// valid return and the local ordinals do not start at zero.
pub fn record(id: u16, i: u32) -> ([u8; 39], f32, bool, u64) {
    let pix = 3 * i + 5;
    let mut row = [0u8; 39];
    let x = if i == 0 { -0.0 } else { i as f64 * 0.125 };
    let y = if i == 0 {
        f64::from_bits(1)
    } else {
        ((i % 97) as f64 - 48.) * 0.25
    };
    let z = (i % 17) as f64 - 8.;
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
pub fn fixture(dir: &Temp, n: u32) {
    opt_codec::encode_registered(
        &dir.report(),
        &dir.archive(),
        header(n).as_bytes(),
        vec![station(6)],
        |emit| {
            for i in 0..n {
                let (row, range, before, ordinal) = record(6, i);
                emit(row, range, before, ordinal)?
            }
            Ok(())
        },
    )
    .unwrap();
}
