//! Publish complete files only. Never emulate no-replace with an existence
//! check followed by an overwriting rename.
use super::*;
use std::path::PathBuf;

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("data"));
        let _ = fs::remove_dir(&self.0);
    }
}
pub(super) fn transaction(
    src: &Path,
    dst: &Path,
    ext: &str,
    build: impl FnOnce(&Path, Option<(&File, &mut [u8; 8])>) -> Result<Value>,
) -> Result<Value> {
    if !dst.extension().is_some_and(|v| v.eq_ignore_ascii_case(ext)) {
        return Err(format!("destination must end in .{ext}"));
    }
    if dst.try_exists().map_err(io)? {
        return Err("refusing to overwrite existing output".into());
    }
    let before = regular(src)?;
    let stamp = before.modified().map_err(io)?;
    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = dst
        .parent()
        .ok_or("no output directory")?
        .join(format!(".opt-{}-{tick}", std::process::id()));
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut private = builder;
        private.mode(0o700);
        private
    };
    builder.create(&dir).map_err(io)?;
    let stage = Stage(dir);
    let part = stage.0.join("data");
    #[cfg(unix)]
    if ext == "ply" && needs_direct_output(&stage.0)? {
        return guarded_output(dst, |file, head| {
            let mut v = build(dst, Some((file, head)))?;
            let after = regular(src)?;
            if after.len() != before.len() || after.modified().map_err(io)? != stamp {
                return Err("source changed during conversion".into());
            }
            v["publication"] = json!("exclusive-create-header-last");
            Ok(v)
        });
    }
    let mut receipt = build(&part, None)?;
    let after = regular(src)?;
    if after.len() != before.len() || after.modified().map_err(io)? != stamp {
        return Err("source changed during conversion".into());
    }
    let mode = match exclusive(&part, dst) {
        Ok(()) => "exclusive",
        #[cfg(unix)]
        Err(e) if unsupported(&e) => {
            let expected = receipt[if ext == "opt" {
                "fileSha256"
            } else {
                "logicalSha256"
            }]
            .as_str()
            .ok_or("missing output digest")?;
            checked_copy(&part, dst, expected, || {
                let current = regular(src)?;
                if current.len() != before.len() || current.modified().map_err(io)? != stamp {
                    return Err("source changed during publication".into());
                }
                Ok(())
            })?;
            "exclusive-create-checked-copy"
        }
        Err(e) => return Err(format!("publish: {e}")),
    };
    receipt["publication"] = json!(mode);
    Ok(receipt)
}

#[cfg(target_os = "macos")]
fn exclusive(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(src.as_os_str().as_bytes())?;
    let b = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: both strings live until the system call returns.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn exclusive(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(existing: *const u16, new: *const u16) -> i32;
    }
    let wide = |p: &Path| -> std::io::Result<Vec<u16>> {
        let mut v: Vec<u16> = p.as_os_str().encode_wide().collect();
        if v.contains(&0) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        v.push(0);
        Ok(v)
    };
    let a = wide(src)?;
    let b = wide(dst)?;
    let mut delays = [20, 40, 80, 160].into_iter();
    loop {
        // SAFETY: both paths are NUL-terminated UTF-16. No replace flag.
        if unsafe { MoveFileW(a.as_ptr(), b.as_ptr()) } != 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if !matches!(error.raw_os_error(), Some(5 | 32 | 33)) {
            return Err(error);
        }
        let Some(ms) = delays.next() else {
            return Err(error);
        };
        thread::sleep(std::time::Duration::from_millis(ms));
    }
}

#[cfg(target_os = "linux")]
fn exclusive(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(src.as_os_str().as_bytes())?;
    let b = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: these are live NUL-terminated paths, relative to the process CWD.
    if unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    } == 0
    {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn exclusive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::hard_link(src, dst)
}

// Some removable volumes reject no-replace rename. A partially copied file
// has no PLY/OPT signature. Never follow or truncate an existing destination.
#[cfg(unix)]
fn checked_copy(
    src: &Path,
    dst: &Path,
    expected: &str,
    ready: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut input = File::open(src).map_err(io)?;
    let size = input.metadata().map_err(io)?.len();
    let mut head = [0; 8];
    input.read_exact(&mut head).map_err(io)?;
    guarded_output(dst, |mut w, signature| {
        *signature = head;
        let mut buf = vec![0; 2 << 20];
        w.write_all(&[0; 8]).map_err(io)?;
        loop {
            let n = input.read(&mut buf).map_err(io)?;
            if n == 0 {
                break;
            }
            w.write_all(&buf[..n]).map_err(io)?;
        }
        w.sync_all().map_err(io)?;
        if w.metadata().map_err(io)?.len() != size {
            return Err("copy size mismatch".into());
        }
        w.seek(SeekFrom::Start(8)).map_err(io)?;
        let mut hash = Sha256::new();
        hash.update(head);
        loop {
            let n = w.read(&mut buf).map_err(io)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        if hex(hash.finalize()) != expected {
            return Err("copy SHA mismatch".into());
        }
        ready()?;
        Ok(())
    })
}

#[cfg(unix)]
fn unsupported(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::Unsupported
        || e.raw_os_error() == Some(libc::ENOTSUP)
        || matches!(e.raw_os_error(), Some(libc::EOPNOTSUPP | libc::ENOSYS))
}

// Probe *only* in our private staging directory. A 44 GB decoded PLY should
// never have to be copied in full just to discover the volume's capabilities.
#[cfg(unix)]
fn needs_direct_output(dir: &Path) -> Result<bool> {
    let a = dir.join("probe");
    let b = dir.join("moved");
    drop(fresh(&a)?);
    let status = exclusive(&a, &b);
    for p in [&a, &b] {
        if let Err(e) = fs::remove_file(p)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(io(e));
        }
    }
    match status {
        Ok(()) => Ok(false),
        Err(e) if unsupported(&e) => Ok(true),
        Err(e) => Err(io(e)),
    }
}

#[cfg(unix)]
fn guarded_output<T>(
    dst: &Path,
    write: impl FnOnce(&File, &mut [u8; 8]) -> Result<T>,
) -> Result<T> {
    use std::os::unix::fs::MetadataExt;
    let mut head = [0u8; 8];
    let out = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(dst)
        .map_err(io)?;
    let same = || -> Result<bool> {
        let path = regular(dst)?;
        let live = out.metadata().map_err(io)?;
        Ok(path.dev() == live.dev() && path.ino() == live.ino())
    };
    let result = (|| {
        let value = write(&out, &mut head)?;
        let mut w = &out;
        if !same()? {
            return Err("destination changed during copy".into());
        }
        w.rewind().map_err(io)?;
        w.write_all(&head).map_err(io)?;
        w.sync_all().map_err(io)?;
        let mut actual = [0; 8];
        read_at(w, 0, &mut actual)?;
        if actual != head || !same()? {
            return Err("publication header mismatch".into());
        }
        Ok(value)
    })();
    if result.is_err() && same().unwrap_or(false) {
        let _ = fs::remove_file(dst);
    }
    result
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn removable_copy_requires_valid_digest_and_stable_source() {
        let dir = std::env::temp_dir().join(format!("opt-volume-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("src");
        let dst = dir.join("dst");
        let raw = b"OPTC\x01\x02\r\nexample";
        fs::write(&src, raw).unwrap();
        let wanted = hex(Sha256::digest(raw));
        assert!(checked_copy(&src, &dst, "bad", || Ok(())).is_err());
        assert!(!dst.exists());
        assert!(
            checked_copy(&src, &dst, &wanted, || {
                assert_eq!(&fs::read(&dst).unwrap()[..8], &[0; 8]);
                Err("simulated source change".to_string())
            })
            .is_err()
        );
        assert!(!dst.exists());
        checked_copy(&src, &dst, &wanted, || Ok(())).unwrap();
        assert!(checked_copy(&src, &dst, &wanted, || Ok(())).is_err());
        assert_eq!(fs::read(&dst).unwrap(), raw);
        fs::remove_dir_all(&dir).unwrap();
    }
}
