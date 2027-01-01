//! Audit every original address, the public metadata and the region query.
use opt_codec::{SpatialIndex, query, registered_directory, visit_registered};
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
