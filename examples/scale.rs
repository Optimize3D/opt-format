//! Repeat one real block directory across a synthetic 15 x 10 grid.
//! This measures the cost of planning reads. Source payloads are shared.
use opt_codec::SpatialIndex;
use std::{env, hint::black_box, time::Instant};

#[derive(Clone, Copy)]
struct TileLeaf {
    start: u64,
    count: u64,
    min: [f64; 3],
    max: [f64; 3],
    stripe: usize,
    block: usize,
    tile: usize,
    coarse: bool,
}

// A box is a conservative query. A reader can repeat this test with
// the planes of its own camera frustum before committing to any I/O.
fn select(leaves: &[TileLeaf], x: f64, y: f64, half: f64, budget: u64) -> Vec<usize> {
    let mut candidates = Vec::new();
    for (i, leaf) in leaves.iter().enumerate() {
        let [a, b, _] = leaf.min;
        let [c, d, _] = leaf.max;
        if x - half > c || y - half > d || x + half < a || y + half < b {
            continue;
        }
        let dx = (a - x).max(x - c).max(0.);
        let dy = (b - y).max(y - d).max(0.);
        candidates.push((!leaf.coarse, dx * dx + dy * dy, i));
    }
    candidates.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let mut left = budget;
    let mut result = vec![];
    for (_, _, i) in candidates {
        if leaves[i].count <= left {
            result.push(i);
            left -= leaves[i].count;
            if left == 0 {
                break;
            }
        }
    }
    result
}
fn main() -> Result<(), String> {
    let path = env::args_os()
        .nth(1)
        .ok_or("Supply the six-station campus OPT")?;
    let source = SpatialIndex::open(path)?;
    let (min, max) = source.bounds();
    let origin: [f64; 3] = std::array::from_fn(|k| 0.5 * (min[k] + max[k]));
    let span = (0..3).map(|i| max[i] - min[i]).fold(0., f64::max);
    let stride = span * 1.125;
    let count = source.count();
    let repetitions = 150u64;
    let total = count.checked_mul(repetitions).ok_or("overflow")?;
    let mut leaves = Vec::new();
    let start = Instant::now();
    for tile in 0..repetitions as usize {
        let offset = [stride * (tile % 15) as f64, stride * (tile / 15) as f64, 0.];
        for leaf in source.leaves() {
            let translate = |a: [f64; 3]| std::array::from_fn(|k| a[k] - origin[k] + offset[k]);
            leaves.push(TileLeaf {
                start: tile as u64 * count,
                count: leaf.count as u64,
                min: translate(leaf.min),
                max: translate(leaf.max),
                stripe: leaf.stripe,
                block: leaf.block,
                tile,
                coarse: leaf.coarse,
            });
        }
    }
    let build_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(leaves.iter().map(|b| b.count).sum::<u64>(), total);
    // Identical camera path and fixed decode budget for every run.
    let budget = 1_000_000;
    let camera = |i: usize| {
        (
            stride * 14. * i as f64 / 119.,
            stride * (i % 10) as f64,
            span * 0.09,
        )
    };
    let mut timings = Vec::new();
    let mut plan = Vec::new();
    let mut rows_selected = 0;
    for i in 0..120 {
        let (x, y, r) = camera(i);
        let t = Instant::now();
        let p = black_box(select(black_box(&leaves), x, y, r, budget));
        timings.push(t.elapsed().as_secs_f64() * 1000.);
        let n = p.iter().map(|&k| leaves[k].count).sum::<u64>();
        assert!(n <= budget);
        if i == 119 {
            plan = p;
            rows_selected = n;
        }
    }
    assert!(!plan.is_empty());
    timings.sort_by(f64::total_cmp);
    let sample_time = Instant::now();
    let mut read = 0;
    let mut largest = 0;
    for &i in &plan {
        let leaf = leaves[i];
        assert_eq!(leaf.start, count * leaf.tile as u64);
        for p in source.points(leaf.stripe, leaf.block)? {
            let id = leaf.start + p.output_row;
            assert!(id < total);
            largest = largest.max(id);
            read += 1;
        }
    }
    assert_eq!(read, rows_selected);
    assert!(largest > u32::MAX as u64);
    let result = serde_json::json!({
        "test":"Repeated directory; one physical archive; one plan decoded",
        "pointsPerTile":count,"instances":repetitions,"logicalRows":total,
        "leaves":leaves.len(),"coarse":leaves.iter().filter(|b|b.coarse).count(),
        "directoryBytes":leaves.len()*std::mem::size_of::<TileLeaf>(),
        "directoryBuildMs":build_ms,"views":timings.len(),"budget":budget,
        "medianPlanMs":(timings[59]+timings[60])/2.,"p95PlanMs":timings[113],
        "readBlocks":plan.len(),"actualRowsDecoded":read,"highestReadId":largest,
        "decodePlanMs":sample_time.elapsed().as_secs_f64()*1000.,"planTimesMs":timings
    });
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    Ok(())
}
