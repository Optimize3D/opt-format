//! Audit every original address, the public metadata and the region query.
use opt_codec::{SpatialIndex, query, registered_directory, verify, visit_registered};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
#[test]
fn campus_vector_preserves_addresses_and_bits() {
    let file = Path::new("samples/rtc360-campus.opt");
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../samples/rtc360-campus.json")).unwrap();
    let bytes = fs::read(file).unwrap();
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    assert_eq!(hash, expected["fileSha256"]);
    let (stations, corrections) = registered_directory(file).unwrap();
    assert_eq!(stations.len(), 1);
    assert_eq!(corrections.len(), 1);
    let mut fingerprint = Sha256::new();
    let mut changed = 0u64;
    let proof = visit_registered(file, |s, p| {
        assert_eq!(s.job, expected["location"]);
        assert_eq!(s.id, 1);
        // This vector uses the actual registered pose. The archived
        // XYZ stream has its own reference digest below.
        assert_eq!(s.pose.map(f64::to_bits), stations[0].pose.map(f64::to_bits));
        if p.xyz.map(f64::to_bits) != p.scanner_xyz.map(f64::to_bits) {
            changed += 1;
        }
        for (axis, value) in p.xyz.iter().enumerate() {
            assert!(*value >= expected["bounds"]["lo"][axis].as_f64().unwrap());
            assert!(*value <= expected["bounds"]["hi"][axis].as_f64().unwrap());
        }
        assert_eq!(p.point_id, p.row * s.cols + p.column);
        assert_eq!(p.rgb_intensity, [p.rgb_intensity[3]; 4]);
        fingerprint.update(p.point_id.to_le_bytes());
        fingerprint.update(p.valid_ordinal.to_le_bytes());
        fingerprint.update(p.range.to_le_bytes());
        fingerprint.update([p.before_turn as u8, p.rgb_intensity[3], p.flags]);
        Ok(())
    })
    .unwrap();
    assert!(changed > 0);
    assert_eq!(proof["logicalSha256"], expected["logicalSha256"]);
    let key: String = fingerprint
        .finalize()
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    assert_eq!(key, stations[0].source_key);
    let index = SpatialIndex::open(file).unwrap();
    let mut map = vec![false; proof["pointCount"].as_u64().unwrap() as usize];
    for b in index.leaves() {
        let points = index.points(b.stripe, b.block).unwrap();
        assert_eq!(points.len(), b.count);
        for p in points {
            assert!(!std::mem::replace(&mut map[p.output_row as usize], true));
        }
    }
    assert!(map.into_iter().all(|x| x));
    let coords: Vec<_> = expected["query"]["box"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let result = query(
        file,
        coords[0..3].try_into().unwrap(),
        coords[3..6].try_into().unwrap(),
    )
    .unwrap();
    assert_eq!(result["matches"], expected["query"]["matches"]);
}

// Simulate a remote immutable object, recording every requested range.
#[test]
fn range_source_reads_only_index_and_one_registered_leaf() {
    use std::sync::{Arc, Mutex};
    struct MemorySource {
        bytes: Arc<Vec<u8>>,
        reads: Arc<Mutex<Vec<(u64, usize)>>>,
    }
    impl opt_codec::RangeSource for MemorySource {
        fn len(&self) -> u64 {
            self.bytes.len() as u64
        }
        fn read_exact_at(&self, offset: u64, dst: &mut [u8]) -> opt_codec::Result<()> {
            self.reads.lock().unwrap().push((offset, dst.len()));
            let start = usize::try_from(offset).map_err(|_| "offset overflow")?;
            let end = start.checked_add(dst.len()).ok_or("range overflow")?;
            dst.copy_from_slice(self.bytes.get(start..end).ok_or("short range")?);
            Ok(())
        }
    }
    let path = Path::new("samples/rtc360-campus.opt");
    let bytes = Arc::new(fs::read(path).unwrap());
    let reads = Arc::new(Mutex::new(Vec::new()));
    let idx = SpatialIndex::open_source(MemorySource {
        bytes: bytes.clone(),
        reads: reads.clone(),
    })
    .unwrap();
    let end = bytes.len();
    let index_bytes = u64::from_le_bytes(bytes[end - 16..end - 8].try_into().unwrap()) as usize;
    assert_eq!(
        *reads.lock().unwrap(),
        [
            (0, 8),
            ((end - 48) as u64, 48),
            ((end - 48 - index_bytes) as u64, index_bytes)
        ]
    );
    assert_eq!(idx.stations().len(), 1);
    let leaf = idx.leaves().next().unwrap();
    assert_eq!(
        leaf.count,
        idx.registered_points(leaf.stripe, leaf.block)
            .unwrap()
            .len()
    );
    assert_eq!(reads.lock().unwrap().len(), 4);
    let selected = idx.registered_points(leaf.stripe, leaf.block).unwrap();
    let mut by_row = std::collections::HashMap::new();
    for p in selected {
        by_row.insert(p.measurement.output_row, p);
    }
    let supported_fields = |p: opt_codec::RegisteredReturn| {
        (
            p.point_id,
            p.valid_ordinal,
            p.row,
            p.column,
            p.before_turn,
            p.range.to_bits(),
            p.range_ticks,
            p.scanner_xyz.map(f64::to_bits),
            p.xyz.map(f64::to_bits),
            p.rgb_intensity,
            p.flags,
        )
    };
    let mut matches = 0;
    visit_registered(path, |station, p| {
        if let Some(leaf_point) = by_row.get(&p.output_row) {
            assert_eq!(leaf_point.station_id, station.id);
            assert_eq!(
                supported_fields(leaf_point.measurement),
                supported_fields(p)
            );
            matches += 1;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(matches, leaf.count);
    assert_eq!(
        idx.verify().unwrap(),
        verify(path).unwrap()["logicalSha256"].as_str().unwrap()
    );
}
