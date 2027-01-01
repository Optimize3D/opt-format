//! Size baseline for the two published campus files only. Check the input SHA-256 before use.
use std::env;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};

fn rows(path: &str) -> impl ExactSizeIterator<Item = [u8; 39]> {
    let mut stream = BufReader::with_capacity(1 << 20, File::open(path).unwrap());
    let mut count = None;
    let mut line = String::new();
    loop {
        line.clear();
        assert!(stream.read_line(&mut line).unwrap() > 0);
        if let Some(n) = line.trim().strip_prefix("element vertex ") {
            count = Some(n.parse::<usize>().unwrap());
        }
        if line.trim() == "end_header" {
            break;
        }
    }
    (0..count.unwrap()).map(move |_| {
        let mut row = [0; 39];
        stream.read_exact(&mut row).unwrap();
        row
    })
}

fn xyz(row: &[u8; 39]) -> [f64; 3] {
    [0, 8, 16].map(|i| f64::from_le_bytes(row[i..i + 8].try_into().unwrap()))
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().collect();
    assert_ne!(args[1], args[2]);
    if args[2].ends_with(".ply") {
        let input = rows(&args[1]);
        let mut out = BufWriter::new(
            OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&args[2])?,
        );
        writeln!(
            out,
            "ply\nformat binary_little_endian 1.0\nelement vertex {}",
            input.size_hint().0
        )?;
        for field in [
            "double x",
            "double y",
            "double z",
            "uchar red",
            "uchar green",
            "uchar blue",
        ] {
            writeln!(out, "property {field}")?;
        }
        writeln!(out, "end_header")?;
        for row in input {
            out.write_all(&row[..27])?;
        }
        return out.flush();
    }
    use e57::{
        E57Reader, E57Writer, Record,
        RecordValue::{Double, Integer},
    };
    assert!(args[2].ends_with(".e57"));
    let file = OpenOptions::new()
        .read(true)
        .create_new(true)
        .write(true)
        .open(&args[2])?;
    let mut writer = E57Writer::new(file, "{d68b05ae-7519-4d0b-afdb-c3e134e7c562}").unwrap();
    let fields = vec![
        Record::CARTESIAN_X_F64,
        Record::CARTESIAN_Y_F64,
        Record::CARTESIAN_Z_F64,
        Record::COLOR_RED_U8,
        Record::COLOR_GREEN_U8,
        Record::COLOR_BLUE_U8,
    ];
    let mut scan = writer
        .add_pointcloud("{179b88b0-cfeb-4326-b818-3ca8302abc21}", fields)
        .unwrap();
    for row in rows(&args[1]) {
        let [x, y, z] = xyz(&row);
        scan.add_point(vec![
            Double(x),
            Double(y),
            Double(z),
            Integer(row[24].into()),
            Integer(row[25].into()),
            Integer(row[26].into()),
        ])
        .unwrap();
    }
    scan.finalize().unwrap();
    drop(scan);
    writer.finalize().unwrap();
    drop(writer);

    E57Reader::validate_crc(BufReader::new(File::open(&args[2])?)).unwrap();
    let mut reader = E57Reader::from_file(&args[2]).unwrap();
    let scans = reader.pointclouds();
    assert_eq!(scans.len(), 1);
    let mut points = reader.pointcloud_raw(&scans[0]).unwrap();
    let mut count = 0usize;
    for row in rows(&args[1]) {
        let values = points.next().unwrap().unwrap();
        assert_eq!(values.len(), 6);
        for (i, original) in xyz(&row).iter().enumerate() {
            match &values[i] {
                Double(value) => assert_eq!(value.to_bits(), original.to_bits()),
                _ => panic!("Expected binary64"),
            }
            match &values[i + 3] {
                Integer(channel) => assert_eq!(*channel, row[i + 24] as i64),
                _ => panic!("Expected RGB8"),
            }
        }
        count += 1;
    }
    assert!(points.next().is_none());
    println!("{count}");
    Ok(())
}
