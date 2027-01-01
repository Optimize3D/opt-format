use std::{env, path::PathBuf, process::ExitCode};
const HELP: &str = "opt encode INPUT.ply OUTPUT.opt\nopt decode INPUT.opt OUTPUT.ply\nopt benchmark INPUT.ply EXISTING_SCRATCH_DIRECTORY\nopt info INPUT.opt\nopt verify INPUT.opt\nopt query INPUT.opt XMIN YMIN ZMIN XMAX YMAX ZMAX";
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let Some(command) = args.first().and_then(|a| a.to_str()) else {
        return Err(HELP.into());
    };
    if matches!(command, "--help" | "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if command == "--version" {
        println!("opt {} (OPT 1.0-1.3)", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let src = PathBuf::from(args.get(1).ok_or(HELP)?);
    let value = match (command, args.len()) {
        ("benchmark", 3) => benchmark(&src, std::path::Path::new(&args[2])),
        ("info", 2) => opt_codec::info(src),
        ("verify", 2) => opt_codec::verify(src),
        ("encode", 3) => opt_codec::encode(src, &args[2]),
        ("decode", 3) => opt_codec::decode(src, &args[2]),
        ("query", 8) => {
            let mut v = [0.; 6];
            for (out, a) in v.iter_mut().zip(&args[2..]) {
                *out = a
                    .to_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or("invalid coordinate")?;
            }
            opt_codec::query(src, [v[0], v[1], v[2]], [v[3], v[4], v[5]])
        }
        _ => return Err(HELP.into()),
    }?;
    println!("{value}");
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("opt: {e}");
            ExitCode::FAILURE
        }
    }
}

fn benchmark(src: &std::path::Path, root: &std::path::Path) -> Result<serde_json::Value, String> {
    use std::{
        fs,
        time::{Instant, SystemTime, UNIX_EPOCH},
    };
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = root.join(format!(".opt-benchmark-{}-{nonce}", std::process::id()));
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut private = builder;
        private.mode(0o700);
        private
    };
    builder.create(&dir).map_err(|e| e.to_string())?;
    let packed = dir.join("test.opt");
    let restored = dir.join("test.ply");
    let mut owned = [false; 2];
    let result = (|| {
        let start = Instant::now();
        let enc = opt_codec::encode(src, &packed)?;
        owned[0] = true;
        let verify = opt_codec::verify(&packed)?;
        let dec = opt_codec::decode(&packed, &restored)?;
        owned[1] = true;
        if dec["logicalSha256"] != enc["logicalSha256"]
            || verify["logicalSha256"] != dec["logicalSha256"]
            || enc["fileSha256"] != dec["fileSha256"]
        {
            return Err("benchmark digest mismatch".to_owned());
        }
        Ok(
            serde_json::json!({"encode":enc,"verify":verify,"decode":dec,"elapsedSeconds":start.elapsed().as_secs_f64()}),
        )
    })();
    for (path, created) in [packed, restored].iter().zip(owned) {
        if created {
            fs::remove_file(path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?
        }
    }
    fs::remove_dir(&dir).map_err(|e| format!("cannot remove {}: {e}", dir.display()))?;
    result
}
