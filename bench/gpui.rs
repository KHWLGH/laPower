// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Deterministic CPU measurements with the original witrn-f64-v1 fixture.
use lapower_core::recording::{
    Energy, Point, Projection, Recording, Signals, Values, CHANNELS, PAGE,
};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

const SIZES: [usize; 3] = [10_000, 100_000, 1_000_000];
const SEED: u32 = 0x6d2b79f5;
const WARMUP: usize = 5;
const RUNS: usize = 20;
const PASSES: usize = 3;
const METRICS: [&str; 5] = [
    "F64Col.push.8channels",
    "integrateEnergy.nullSegments",
    "integrateEnergy.withSegments",
    "rangeStats",
    "projection.byX",
];

fn fingerprint(columns: &[&[f64]]) -> String {
    let mut digest = Sha256::new();
    for col in columns {
        for value in *col {
            let bits = if value.is_nan() {
                0x7ff8_0000_0000_0000
            } else {
                value.to_bits()
            };
            digest.update(bits.to_le_bytes());
        }
    }
    format!("{:x}", digest.finalize())
}

struct Fixture {
    x: Vec<f64>,
    wall: Vec<f64>,
    ys: [Vec<f64>; CHANNELS],
    segments: Vec<f64>,
}

impl Fixture {
    fn generate(n: usize) -> Self {
        let mut seed = SEED;
        let mut ys = std::array::from_fn(|_| Vec::with_capacity(n));
        for i in 0..n {
            for (ch, values) in ys.iter_mut().enumerate() {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let offset = match ch {
                    0 => 12.,
                    3 => 24.,
                    _ => 0.,
                };
                let mut y = (f64::from(seed & 0xffff) - 32768.) / 4096. + offset;
                if i % 8191 == 4095 {
                    y += if ch % 2 == 0 { 1024. } else { -1024. };
                }
                values.push(match i {
                    1 => -0.,
                    2 => 0.,
                    _ if (i + ch * 13) % 257 == 256 => f64::NAN,
                    _ => y,
                });
            }
        }
        let mut segments: Vec<_> = (0..n).map(|i| (i / (n / 64)) as f64).collect();
        segments[n - n / 50..].fill(f64::NAN);
        Self {
            x: (0..n).map(|i| (i * 10) as f64 / 1000.).collect(),
            wall: (0..n)
                .map(|i| 1_704_067_200_000. + (i * 10) as f64)
                .collect(),
            ys,
            segments,
        }
    }

    fn inputs(&self) -> Value {
        let mut samples = vec![self.x.as_slice(), self.wall.as_slice()];
        samples.extend(self.ys.iter().map(Vec::as_slice));
        json!({
            "samples": fingerprint(&samples),
            "segments": fingerprint(&[&self.segments]),
        })
    }

    fn values(&self, index: usize) -> Values {
        std::array::from_fn(|i| self.ys[i][index])
    }

    fn append(&self) -> Vec<Signals> {
        let mut pages = Vec::with_capacity(self.x.len().div_ceil(PAGE));
        for start in (0..self.x.len()).step_by(PAGE) {
            let mut page = Signals::default();
            for i in start..self.x.len().min(start + PAGE) {
                page.push(self.values(i));
            }
            pages.push(page);
        }
        pages
    }

    fn recording(&self) -> Recording {
        let mut data = Recording::default();
        for i in 0..self.x.len() {
            data.push(Point {
                x: self.x[i],
                wall_ms: self.wall[i],
                values: self.values(i),
                interval_ms: 10.,
                segment: self.segments[i],
                magnitude: f64::NAN,
            });
        }
        data
    }

    fn energy(&self, segmented: bool) -> Energy {
        let range = 7..self.x.len() - 1;
        Energy::integrate(
            &self.x[range.clone()],
            &self.ys[1][range.clone()],
            &self.ys[2][range.clone()],
            segmented.then(|| &self.segments[range]),
        )
    }
}

// Drop the previous result inside the next timed block, as in the original benchmark.
fn timed<T>(mut f: impl FnMut() -> T) -> Vec<f64> {
    let mut result = None;
    let mut times = Vec::with_capacity(RUNS);
    for i in 0..WARMUP + RUNS {
        let start = Instant::now();
        result = Some(black_box(f()));
        if i >= WARMUP {
            times.push(start.elapsed().as_secs_f64() * 1000.);
        }
    }
    black_box(result);
    times
}

#[derive(Serialize)]
struct Geometry {
    indices: Vec<usize>,
    connect: Vec<u8>,
}

fn verify(data: &Fixture, recording: &Recording, golden: &Value) {
    let pages = data.append();
    for i in 0..data.x.len() {
        let p = recording.at(i);
        assert_eq!(p.x.to_bits(), data.x[i].to_bits());
        assert_eq!(p.wall_ms.to_bits(), data.wall[i].to_bits());
        assert_eq!(p.segment.to_bits(), data.segments[i].to_bits());
        for (channel, y) in p.values.iter().enumerate() {
            let expected = data.ys[channel][i].to_bits();
            assert_eq!(y.to_bits(), expected);
            assert_eq!(pages[i / PAGE].get(channel, i % PAGE).to_bits(), expected);
        }
    }
    drop(pages);
    let selected = 7..data.x.len() - 7;
    let mut projection = Projection::default();
    projection.update(recording, 0., recording.last_x(), 1200, [true; CHANNELS]);
    let check_energy = |energy: Energy, expected: &Value| {
        assert_eq!(Some(energy.wh), expected["wh"].as_f64());
        assert_eq!(Some(energy.mah), expected["mah"].as_f64());
    };
    check_energy(data.energy(false), &golden["energy"]);
    check_energy(data.energy(true), &golden["segmented"]);
    let stats = recording.stats(selected);
    check_energy(stats.energy, &golden["stats"]["energy"]);
    assert_eq!(
        golden["stats"]["signals"].as_array().unwrap().len(),
        stats.signals.len()
    );
    for (i, signal) in stats.signals.iter().enumerate() {
        // JS serializes integral f64 values as JSON integers. Compare their numeric values exactly.
        let expected = &golden["stats"]["signals"][i];
        assert_eq!(Some(signal.min), expected["min"].as_f64());
        assert_eq!(Some(signal.max), expected["max"].as_f64());
        assert_eq!(Some(signal.sum), expected["sum"].as_f64());
        assert_eq!(signal.count, expected["count"].as_u64().unwrap() as usize);
    }
    let geometry: Vec<Geometry> = projection
        .lines
        .iter()
        .enumerate()
        .map(|(ch, line)| {
            for v in line {
                assert_eq!(v.x.to_bits(), data.x[v.index].to_bits());
                assert_eq!(v.y.to_bits(), data.ys[ch][v.index].to_bits());
            }
            Geometry {
                indices: line.iter().map(|v| v.index).collect(),
                connect: line.iter().map(|v| u8::from(v.connect)).collect(),
            }
        })
        .collect();
    let bytes = serde_json::to_vec(&geometry).unwrap();
    assert_eq!(
        golden["geometrySha256"],
        format!("{:x}", Sha256::digest(bytes))
    );
    assert_eq!(
        golden["vertices"],
        json!(geometry.iter().map(|g| g.indices.len()).collect::<Vec<_>>())
    );
}

fn quantile(mut samples: Vec<f64>, percentile: usize) -> f64 {
    samples.sort_unstable_by(f64::total_cmp);
    samples[(samples.len() * percentile).div_ceil(100) - 1]
}

fn measure(data: &Fixture, recording: &Recording, historical: &Value) -> Vec<Value> {
    let n = data.x.len();
    let mut projection = Projection::default();
    let passes: Vec<_> = (0..PASSES)
        .map(|_| {
            [
                timed(|| data.append()),
                timed(|| data.energy(false)),
                timed(|| data.energy(true)),
                timed(|| recording.stats(7..n - 7)),
                timed(|| {
                    projection.update(recording, 0., recording.last_x(), 1200, [true; CHANNELS]);
                    black_box(&projection);
                }),
            ]
        })
        .collect();
    METRICS
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let raw: Vec<_> = passes.iter().map(|pass| &pass[index]).collect();
            let summary = |p| quantile(raw.iter().map(|v| quantile((*v).clone(), p)).collect(), 50);
            let p50 = summary(50);
            let p95 = summary(95);
            let key = format!("{name}@{n}");
            let reference = &historical[&key];
            let old = reference["p50"]
                .as_f64()
                .map_or_else(|| "-".to_owned(), |value| format!("{value:.4}"));
            println!("{key:42} {p50:>10.4} {p95:>10.4} {old:>12}");
            json!({"name":name, "gpui":{"p50":p50,"p95":p95,"rawMs":raw}, "historical":reference})
        })
        .collect()
}

fn verify_baseline(baseline: &Value) {
    assert_eq!(baseline["schema"], "witrn-baseline-v1");
    assert_eq!(baseline["bench"], "core");
    assert_eq!(baseline["fixture"]["version"], "witrn-f64-v1");
    assert_eq!(baseline["fixture"]["seed"], SEED);
    assert_eq!(baseline["fixture"]["segments"], "segments-v1");
    assert_eq!(baseline["sizes"], json!(SIZES));
    assert_eq!(baseline["inputs"].as_object().unwrap().len(), SIZES.len());
    assert_eq!(baseline["warmup"], WARMUP);
    assert_eq!(baseline["passes"], PASSES);
    assert_eq!(baseline["runs"], RUNS);
    let ops = baseline["ops"].as_object().unwrap();
    assert_eq!(ops.len(), 10);
    // The old stripe rebuild and cached flatten have no comparable GPUI operation.
    // Validate their historical contracts without charging them to the new projection.
    for size in &SIZES[1..] {
        for (name, repeat) in [
            (METRICS[0], 1),
            (METRICS[1], 1),
            (METRICS[2], 1),
            ("SeriesBuckets.rebuild.full", 1),
            ("SeriesBuckets.flatten.reused", 32768),
        ] {
            let op = &ops[&format!("{name}@{size}")];
            assert_eq!(op["repeat"], repeat);
            let p50 = op["p50"].as_f64().unwrap();
            assert!(p50 * f64::from(repeat) >= 0.2 && op["p95"].as_f64().unwrap() >= p50);
        }
    }
}

fn main() {
    let mut verify_only = false;
    let mut output = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--verify-baseline" | "--test") => verify_only = true,
            Some("--bench") => (),
            Some("--output") => {
                output = Some(PathBuf::from(args.next().expect("missing output path")))
            }
            _ => panic!("unknown argument: {arg:?}"),
        }
    }
    let baseline: Value = serde_json::from_str(include_str!("baselines/core.json")).unwrap();
    let golden: Value =
        serde_json::from_str(include_str!("baselines/recording-golden.json")).unwrap();
    verify_baseline(&baseline);
    if !verify_only {
        if cfg!(debug_assertions) {
            panic!("timing requires a release build");
        }
        println!(
            "{:42} {:>10} {:>10} {:>12}",
            "CPU (ms)", "p50", "p95", "legacy p50"
        );
    }
    let mut results = Vec::new();
    for n in SIZES {
        let data = Fixture::generate(n);
        let inputs = data.inputs();
        assert_eq!(inputs, baseline["inputs"][n.to_string()]);
        let recording = data.recording();
        verify(&data, &recording, &golden["cases"][n.to_string()]);
        if !verify_only {
            let metrics = measure(&data, &recording, &baseline["ops"]);
            results.push(json!({
                "n":n,"metrics":metrics,"recordingBytes":recording.buffer_bytes(),
                "vertices":golden["cases"][n.to_string()]["vertices"],
                "inputSha256":inputs["samples"], "segmentsSha256":inputs["segments"],
            }));
        }
    }
    println!("Passed: historical baseline (10 operations), inputs, energy, statistics and geometry at {SIZES:?}");
    if let Some(path) = output {
        let report = json!({
            "schema":"lapower-gpui-cpu-v1","layer":"CPU, milliseconds",
            "warmup": WARMUP,"runs":RUNS,"passes":PASSES,
            "referenceCommit":golden["commit"], "verified":true, "results":results,
        });
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
}
