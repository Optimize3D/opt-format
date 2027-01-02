use opt_codec::{decode, encode, info, query, verify};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "opt-시험 {}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn paths(&self) -> [PathBuf; 3] {
        ["a.ply", "B.OPT", "restored.ply"].map(|s| self.0.join(s))
    }
    fn clean(&self) {
        assert!(fs::read_dir(&self.0).unwrap().all(|f| {
            !f.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".opt-")
        }))
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}

fn points(n: u32) -> Vec<u8> {
    let mut raw=format!("ply\nformat binary_little_endian 1.0\ncomment test\nelement vertex {n}\nproperty double x\nproperty short y\nproperty float z\nproperty uint source_index_low\nproperty uint source_index_high\nproperty uint edit_address_low\nproperty uint edit_address_high\nproperty int label\nproperty uchar red\nproperty char q\nproperty ushort reflectance\nproperty double custom\nend_header\n").into_bytes();
    for i in 0..n {
        raw.extend((i as f64).to_le_bytes());
        raw.extend((-(i as i16).wrapping_abs().max(0)).to_le_bytes());
        raw.extend((-0.0f32).to_le_bytes());
        for v in [!i, 0xffff_ffff, i, 42, i % 7] {
            raw.extend(v.to_le_bytes())
        }
        raw.extend([i as u8, 128]);
        raw.extend((!i as u16).to_le_bytes());
        raw.extend((0x7ff8_0000_0000_0000u64 + i as u64).to_le_bytes());
    }
    raw
}
fn indexed(bytes: &[u8], edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let at = bytes.len() - 48;
    let n = u64::from_le_bytes(bytes[at + 32..at + 40].try_into().unwrap()) as usize;
    let mut value: serde_json::Value = serde_json::from_slice(&bytes[at - n..at]).unwrap();
    edit(&mut value);
    let index = serde_json::to_vec(&value).unwrap();
    let mut out = bytes[..at - n].to_vec();
    out.extend(&index);
    out.extend(Sha256::digest(&index));
    out.extend((index.len() as u64).to_le_bytes());
    out.extend(&bytes[..8]);
    out
}
fn fixture(n: u32) -> (Tmp, [PathBuf; 3]) {
    let tmp = Tmp::new();
    let paths = tmp.paths();
    fs::write(&paths[0], points(n)).unwrap();
    encode(&paths[0], &paths[1]).unwrap();
    (tmp, paths)
}
#[test]
fn bits_ids_and_inclusive_region() {
    let (_tmp, [a, b, c]) = fixture(66001);
    let check = verify(&b).unwrap();
    let region = query(&b, [0., 0., 0.], [0., 0., 0.]).unwrap();
    assert_eq!(region["matches"], 1);
    assert_eq!(region["examples"][0]["id"], u64::MAX.to_string());
    assert!(region["blocksRead"].as_u64().unwrap() < 3);
    assert_eq!(
        decode(&b, &c).unwrap()["logicalSha256"],
        check["logicalSha256"]
    );
    assert_eq!(fs::read(a).unwrap(), fs::read(c).unwrap());
    assert!(query(&b, [f64::NAN; 3], [1.; 3]).is_err());
    assert!(query(&b, [2.; 3], [1.; 3]).is_err());
}
#[test]
fn existing_destinations_and_races() {
    let (tmp, [a, b, c]) = fixture(100);
    let original = fs::read(&b).unwrap();
    assert!(encode(&a, &b).is_err());
    assert_eq!(fs::read(&b).unwrap(), original);
    fs::write(&c, b"keep").unwrap();
    assert!(decode(&b, &c).is_err());
    assert_eq!(fs::read(&c).unwrap(), b"keep");
    let dst = tmp.0.join("race.opt");
    std::thread::scope(|s| {
        let jobs: Vec<_> = (0..8).map(|_| s.spawn(|| encode(&a, &dst))).collect();
        assert_eq!(
            jobs.into_iter()
                .map(|j| j.join().unwrap())
                .filter(Result::is_ok)
                .count(),
            1
        );
    });
    verify(dst).unwrap();
    tmp.clean();
}
#[test]
fn malformed_sources_fail_cleanly() {
    let tmp = Tmp::new();
    let [a, b, _] = tmp.paths();
    for data in [
        vec![],
        b"ply\nformat ascii 1.0\nend_header\n".to_vec(),
        points(0),
        points(1)[..120].to_vec(),
        [points(1), vec![1]].concat(),
    ] {
        fs::write(&a, data).unwrap();
        assert!(encode(&a, &b).is_err());
        assert!(!b.exists())
    }
    let mut v = points(1);
    let start = v.windows(11).position(|s| s == b"end_header\n").unwrap() + 11;
    v[start..start + 8].copy_from_slice(&f64::INFINITY.to_le_bytes());
    fs::write(&a, v).unwrap();
    assert!(encode(&a, &b).is_err());
    tmp.clean();
}
fn rejects(p: &Path, out: &Path, b: &[u8]) {
    fs::write(p, b).unwrap();
    assert!(verify(p).is_err());
    assert!(decode(p, out).is_err());
    assert!(!out.exists())
}
#[test]
fn bitflips_truncation_and_forged_index() {
    let (tmp, [_, p, out]) = fixture(4097);
    let original = fs::read(&p).unwrap();
    for k in [
        0,
        4,
        5,
        7,
        8,
        12,
        100,
        original.len() - 49,
        original.len() - 47,
        original.len() - 16,
        original.len() - 1,
    ] {
        let mut bad = original.clone();
        bad[k] ^= 0x80;
        rejects(&p, &out, &bad);
        if k == 8 {
            assert_eq!(info(&p).unwrap()["verification"], "index only")
        }
    }
    for n in [0, 8, 16, 55, original.len() - 1] {
        rejects(&p, &out, &original[..n])
    }
    for key in ["first", "n", "proof"] {
        let b = indexed(&original, |v| v["stripes"][0][key] = serde_json::json!(42));
        rejects(&p, &out, &b);
    }
    for b in [
        indexed(&original, |v| {
            v["sha256"] = serde_json::json!("f".repeat(64))
        }),
        indexed(&original, |v| {
            v["stripes"][0]["blocks"][0]["model"] =
                serde_json::json!({"axis":4,"surface":{"Plane":[0,0,0]}})
        }),
        indexed(&original, |v| {
            v["stripes"][0]["blocks"][0]["columns"][0]["bytes"] = serde_json::json!(u32::MAX)
        }),
        indexed(&original, |v| {
            v["stripes"][0]["blocks"][0]["columns"][0]["mode"] = serde_json::json!(5)
        }),
    ] {
        rejects(&p, &out, &b)
    }
    tmp.clean();
}
#[test]
fn compatible_legacy_subset() {
    let (_tmp, [a, p, out]) = fixture(53);
    let original = fs::read(&p).unwrap();
    for version in 0..=2 {
        let mut bytes = indexed(&original, |v| {
            v["stripes"][0].as_object_mut().unwrap().remove("proof");
        });
        bytes[5] = version;
        let n = bytes.len();
        bytes[n - 3] = version;
        fs::write(&p, bytes).unwrap();
        assert_eq!(verify(&p).unwrap()["version"], format!("1.{version}"));
        decode(&p, &out).unwrap();
        assert_eq!(fs::read(&a).unwrap(), fs::read(&out).unwrap());
        fs::remove_file(&out).unwrap()
    }
}
#[test]
fn cli_is_nonzero_on_error() {
    let tmp = Tmp::new();
    let p = tmp.0.join("missing.opt");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_opt"))
        .arg("verify")
        .arg(p)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!out.stderr.is_empty());
}

#[test]
fn label_patch_keeps_the_base_auditable() {
    let (_tmp, [a, b, c]) = fixture(4);
    let bytes = fs::read(&b).unwrap();
    let mut ply = fs::read(a).unwrap();
    let head = ply.windows(11).position(|s| s == b"end_header\n").unwrap() + 11;
    let row_bytes = (ply.len() - head) / 4;
    let label = 9i32.to_le_bytes();
    for row in ply[head..].chunks_exact_mut(row_bytes) {
        row[30..34].copy_from_slice(&label);
    }
    // 1.1 uses a contiguous replacement column after the base payload.
    let index_at = bytes.len()
        - 48
        - u64::from_le_bytes(bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap()) as usize;
    let mut base_label = 0;
    let mut edited = indexed(&bytes, |v| {
        let stripe = &mut v["stripes"][0];
        stripe["proof"] = serde_json::json!(sha(&ply[head..]));
        let block = &mut stripe["blocks"][0];
        base_label = 8 + block["columns"].as_array().unwrap()[..8]
            .iter()
            .map(|c| c["bytes"].as_u64().unwrap() as usize)
            .sum::<usize>();
        block["patch"] = serde_json::json!({"offset":index_at,"column":{"bytes":4,"mode":0,"crc":crc32c::crc32c(&label)}});
        v["sha256"] = serde_json::json!(sha(&ply));
    });
    edited.splice(index_at..index_at, label);
    edited[5] = 1;
    let n = edited.len();
    edited[n - 3] = 1;
    fs::write(&b, &edited).unwrap();
    decode(&b, &c).unwrap();
    assert_eq!(fs::read(&c).unwrap(), ply);
    fs::remove_file(&c).unwrap();
    let mut damaged = edited.clone();
    damaged[base_label] ^= 1;
    rejects(&b, &c, &damaged);
    edited[index_at] ^= 1;
    rejects(&b, &c, &edited);
}

#[test]
fn ffi_invalid_input_returns_owned_error() {
    // SAFETY: the C interface accepts null for error reporting.
    unsafe {
        let p = opt_codec::ffi::opt_run(std::ptr::null(), std::ptr::null(), std::ptr::null());
        assert!(!p.is_null());
        let result: serde_json::Value =
            serde_json::from_slice(std::ffi::CStr::from_ptr(p).to_bytes()).unwrap();
        assert_eq!(result["ok"], false);
        opt_codec::ffi::opt_free(p);
        opt_codec::ffi::opt_free(std::ptr::null_mut());
    }
}

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

#[test]
fn sparse_digest_binds_order_and_header() {
    let (_tmp, [a, p, out]) = fixture(123);
    let bytes = fs::read(&p).unwrap();
    let sparse = indexed(&bytes, |v| {
        let mut root = b"suite.opt.stripes.v1".to_vec();
        root.extend(Sha256::digest(v["header"].as_str().unwrap().as_bytes()));
        let s = &v["stripes"][0];
        root.extend(0u64.to_le_bytes());
        root.extend(123u64.to_le_bytes());
        root.extend(s["proof"].as_str().unwrap().as_bytes());
        v["stripe_root"] = serde_json::json!(sha(&root));
        v["sha256"] = serde_json::json!("");
    });
    fs::write(&p, &sparse).unwrap();
    assert_eq!(
        verify(&p).unwrap()["logicalSha256"],
        sha(&fs::read(&a).unwrap())
    );
    decode(&p, &out).unwrap();
    assert_eq!(fs::read(&a).unwrap(), fs::read(&out).unwrap());
    fs::remove_file(&out).unwrap();
    let bad = indexed(&sparse, |v| {
        v["stripe_root"] = serde_json::json!("0".repeat(64))
    });
    rejects(&p, &out, &bad);
}

#[test]
fn benchmark_cleans_its_files_only() {
    let (tmp, [a, p, _]) = fixture(8192);
    let files = || fs::read_dir(&tmp.0).unwrap().count();
    let before = files();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_opt"))
        .arg("benchmark")
        .arg(&a)
        .arg(&tmp.0)
        .output()
        .unwrap();
    assert!(result.status.success());
    let v: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(v["encode"]["logicalSha256"], v["decode"]["logicalSha256"]);
    assert_eq!(files(), before);
    assert!(p.exists() && a.exists());
}

#[test]
fn multistripe_restore_and_late_damage() {
    let tmp = Tmp::new();
    let [a, p, out] = tmp.paths();
    let n = 1_048_589u32;
    let mut raw=format!("ply\nformat binary_little_endian 1.0\nelement vertex {n}\nproperty float x\nproperty float y\nproperty float z\nend_header\n").into_bytes();
    for j in 0..n {
        raw.extend((j as f32).to_le_bytes());
        raw.extend([0u8; 8])
    }
    fs::write(&a, &raw).unwrap();
    encode(&a, &p).unwrap();
    decode(&p, &out).unwrap();
    assert_eq!(fs::read(&out).unwrap(), raw);
    fs::remove_file(&out).unwrap();
    let bad = indexed(&fs::read(&p).unwrap(), |v| {
        v["stripes"][1]["proof"] = serde_json::json!("0".repeat(64))
    });
    rejects(&p, &out, &bad);
    tmp.clean();
}

#[cfg(windows)]
#[test]
fn locked_destination_is_never_overwritten() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_tmp, [_, p, out]) = fixture(32);
    fs::write(&out, b"untouched").unwrap();
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&out)
        .unwrap();
    assert!(decode(&p, &out).is_err());
    drop(handle);
    assert_eq!(fs::read(&out).unwrap(), b"untouched");
}

#[test]
fn generic_spatial_permutation_preserves_original_rows() {
    let temp = Tmp::new();
    let [src, archive, restored] = temp.paths();
    let mut data = b"ply\nformat binary_little_endian 1.0\nelement vertex 3\nproperty double x\nproperty double y\nproperty double z\nend_header\n".to_vec();
    for x in [3.0f64, 1.0, 2.0] {
        for v in [x, 0.0, 0.0] {
            data.extend(v.to_le_bytes());
        }
    }
    let generic = src.with_file_name("shuffled.ply");
    let packed = archive.with_file_name("shuffled.opt");
    fs::write(&generic, &data).unwrap();
    encode(&generic, &packed).unwrap();
    let idx = opt_codec::SpatialIndex::open(&packed).unwrap();
    let b = idx.leaves().next().unwrap();
    let points = idx.points(b.stripe, b.block).unwrap();
    assert_eq!(
        points.iter().map(|p| p.output_row).collect::<Vec<_>>(),
        [1, 2, 0]
    );
    for point in points {
        assert_eq!(point.xyz[0], [3., 1., 2.][point.output_row as usize]);
    }
    assert!(idx.registered_points(b.stripe, b.block).is_err());
    assert!(idx.stations().is_empty());
    assert_eq!(
        idx.verify().unwrap(),
        verify(&packed).unwrap()["logicalSha256"].as_str().unwrap()
    );
    decode(&packed, &restored).unwrap();
    assert_eq!(fs::read(restored).unwrap(), data);
}
