// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Paired CPU measurements, driven by gpui.mjs with the old benchmark's exact bytes.
use lapower_lib::recording::{
    Energy, Point, Projection, Recording, Signals, Values, CHANNELS, PAGE,
};
use serde_json::{json, Value};
use std::hint::black_box;
use std::io::{self, Read};
use std::time::Instant;

struct Fixture {
    x: Vec<f64>,
    wall: Vec<f64>,
    ys: [Vec<f64>; CHANNELS],
    segments: Vec<f64>,
}

impl Fixture {
    fn read() -> Self {
        let mut bytes = Vec::new();
        io::stdin().read_to_end(&mut bytes).unwrap();
        let stride = bytes.len() / (CHANNELS + 3);
        assert!(stride.is_multiple_of(8) && stride >= 80);
        assert_eq!(bytes.len(), stride * (CHANNELS + 3));
        let mut columns = bytes.chunks_exact(stride).map(|col| {
            col.as_chunks::<8>()
                .0
                .iter()
                .copied()
                .map(f64::from_le_bytes)
                .collect()
        });
        Self {
            x: columns.next().unwrap(),
            wall: columns.next().unwrap(),
            ys: std::array::from_fn(|_| columns.next().unwrap()),
            segments: columns.next().unwrap(),
        }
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

// Drop the previous result inside the next timed block, like bench/core.mjs.
fn timed<T>(mut f: impl FnMut() -> T) -> Vec<f64> {
    let mut result = None;
    let mut times = Vec::with_capacity(20);
    for i in 0..25 {
        let start = Instant::now();
        result = Some(black_box(f()));
        if i >= 5 {
            times.push(start.elapsed().as_secs_f64() * 1000.);
        }
    }
    black_box(result);
    times
}

fn main() {
    #[cfg(feature = "bench-window")]
    if std::env::args().any(|arg| arg == "--window") {
        return lapower_lib::bench_window::run();
    }
    let data = Fixture::read();
    let recording = data.recording();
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
    let passes: Vec<_> = (0..3)
        .map(|_| {
            json!({
                "F64Col.push.8channels":timed(|| data.append()),
                "integrateEnergy.nullSegments":timed(|| data.energy(false)),
                "integrateEnergy.withSegments":timed(|| data.energy(true)),
                "rangeStats": timed(|| recording.stats(selected.clone())),
                "projection.byX":timed(|| {
                    projection.update(&recording,0.,recording.last_x(),1200,[true;8]);
                    black_box(&projection);
                })
            })
        })
        .collect();
    let energy = |e: Energy| json!({"wh":e.wh,"mah":e.mah});
    let stats = recording.stats(selected);
    let signals = stats
        .signals
        .iter()
        .map(|s| json!({"min":s.min,"max":s.max,"count":s.count,"sum":s.sum}))
        .collect::<Vec<_>>();
    let geometry: Vec<Value> = projection
        .lines
        .iter()
        .enumerate()
        .map(|(ch, line)| {
            for v in line {
                assert_eq!(v.x.to_bits(), data.x[v.index].to_bits());
                assert_eq!(v.y.to_bits(), data.ys[ch][v.index].to_bits());
            }
            json!({
                "indices":line.iter().map(|v|v.index).collect::<Vec<_>>(),
                "connect":line.iter().map(|v|u8::from(v.connect)).collect::<Vec<_>>()
            })
        })
        .collect();
    println!(
        "{}",
        json!({
            "passes":passes,"geometry":geometry,
            "stats":{"signals":signals,"energy":energy(stats.energy)},
            "energy":energy(data.energy(false)),"segmented":energy(data.energy(true)),
            "recordingBytes":recording.buffer_bytes()
        })
    );
}
