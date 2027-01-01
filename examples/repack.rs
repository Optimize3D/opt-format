//! Round-trip an already registered mode 8 archive, preserving its ray metadata.
//! Intended for the small public sample. For large files, stream through a
//! bounded workspace instead of collecting all returns in RAM.
use opt_codec::{RegisteredReturn, encode_with_axes, registered_directory, visit_registered};
use std::{env, path::PathBuf};

fn row(p: RegisteredReturn, station: u16) -> [u8; 39] {
    let mut b = [0; 39];
    for (chunk, x) in b[..24].chunks_exact_mut(8).zip(p.xyz) {
        chunk.copy_from_slice(&x.to_le_bytes());
    }
    b[24..28].copy_from_slice(&p.rgb_intensity);
    b[28..30].copy_from_slice(&station.to_le_bytes());
    b[30..34].copy_from_slice(&p.row.to_le_bytes());
    b[34..38].copy_from_slice(&p.column.to_le_bytes());
    b[38] = p.flags;
    b
}

fn main() -> Result<(), String> {
    let source = PathBuf::from("samples/rtc360-campus.opt");
    let out = PathBuf::from(env::args_os().nth(1).ok_or("Supply a new .opt path")?);
    let (stations, corrections) = registered_directory(&source)?;
    let mut records = Vec::new();
    let proof = visit_registered(&source, |s, p| {
        let b = row(p, s.id);
        records.push((b, p.range, p.before_turn, u64::from(p.valid_ordinal)));
        Ok(())
    })?;
    let n = records.len();
    let header = format!(
        "ply\nformat binary_little_endian 1.0\ncomment coordinate_unit m\ncomment RTC360 | Mokpo National Maritime University campus, Republic of Korea\nelement vertex {n}\nproperty double x\nproperty double y\nproperty double z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar intensity\nproperty ushort station_id\nproperty uint row_index\nproperty uint column_index\nproperty uchar rtc360_flags\nend_header\n"
    );
    let r = encode_with_axes(
        &source,
        &out,
        header.as_bytes(),
        stations,
        corrections,
        |emit| {
            for &(b, d, turn, i) in &records {
                emit(b, d, turn, i)?
            }
            Ok(())
        },
    )?;
    assert_eq!(r["logicalSha256"], proof["logicalSha256"]);
    let second = visit_registered(out, |s, p| {
        let (b, d, turn, i) = &records[p.output_row as usize];
        assert_eq!(row(p, s.id), *b);
        assert_eq!(
            (p.range.to_bits(), p.before_turn, u64::from(p.valid_ordinal)),
            (d.to_bits(), *turn, *i)
        );
        Ok(())
    })?;
    assert_eq!(proof, second);
    println!("{second}");
    Ok(())
}
