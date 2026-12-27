// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! The native measurement store. Completed pages are shared with immutable exports.
//! All time and signal values retain their original f64 bits, including signed zero.

pub mod csv;
pub mod plot;
mod projection;
pub use projection::{Projection, Vertex};

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

// Each dense f64 column uses 16 KiB per page. The peak index is local to a page.
pub const PAGE: usize = 2048;
pub const CHANNELS: usize = 8;
pub const BYTES_PER_POINT: usize = 112;
const TILE: usize = 32;
const GROUP: usize = 256;
const SUPER_BLOCKS: usize = 8;
const SUPER_SPAN: usize = SUPER_BLOCKS * PAGE;
const _: () = assert!(
    PAGE > 0
        && PAGE <= u16::MAX as usize + 1
        && SUPER_SPAN <= u16::MAX as usize + 1
        && PAGE.is_multiple_of(GROUP)
        && GROUP.is_multiple_of(TILE)
        && TILE == u32::BITS as usize
);
pub type Values = [f64; CHANNELS];

pub fn point_limit(megabytes: usize) -> usize {
    megabytes.clamp(64, 8192) * 1024 * 1024 / BYTES_PER_POINT
}

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f64,
    pub wall_ms: f64,
    pub values: Values,
    pub interval_ms: f64,
    pub segment: f64,
    pub magnitude: f64,
}

impl Point {
    pub fn amps(&self) -> f64 {
        current_magnitude(self.values[1], self.magnitude)
    }
}

fn current_magnitude(current: f64, magnitude: f64) -> f64 {
    if magnitude.is_finite() && magnitude >= current.abs() {
        magnitude
    } else {
        current.abs()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub min: f64,
    pub max: f64,
    pub count: usize,
    pub sum: f64,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            count: 0,
            sum: 0.,
        }
    }
}

impl Stats {
    pub fn mean(self) -> f64 {
        self.sum / self.count as f64
    }

    fn add(&mut self, v: f64) {
        if v.is_finite() {
            if v < self.min {
                self.min = v;
            }
            if v > self.max {
                self.max = v;
            }
            self.count += 1;
            self.sum += v;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Energy {
    pub wh: f64,
    pub mah: f64,
}

impl Energy {
    fn add_point(&mut self, previous_x: f64, previous_segment: f64, p: Point) {
        if !p.segment.is_finite() || p.segment == previous_segment {
            self.step(
                (p.x - previous_x) / 3600.,
                p.amps(),
                p.values[2],
                step_limit(p.interval_ms),
            );
        }
    }

    #[inline]
    fn step(&mut self, hours: f64, amps: f64, watts: f64, limit: f64) {
        if hours >= 0. && hours * 3600. <= limit && amps.is_finite() && watts.is_finite() {
            self.wh += watts.abs() * hours;
            self.mah += amps.abs() * 1000. * hours;
        }
    }

    /// Integrate an inclusive pair of endpoints. A crop never borrows the preceding sample.
    pub fn integrate(x: &[f64], current: &[f64], power: &[f64], segments: Option<&[f64]>) -> Self {
        let mut energy = Self::default();
        energy.add_columns(x, current, power, segments);
        energy
    }

    fn add_columns(&mut self, x: &[f64], current: &[f64], power: &[f64], segments: Option<&[f64]>) {
        let len = x.len();
        assert_eq!(len, current.len());
        assert_eq!(len, power.len());
        if let Some(segments) = segments {
            assert_eq!(len, segments.len());
            for i in 1..len {
                let seg = segments[i];
                if seg.is_finite() && seg != segments[i - 1] {
                    continue;
                }
                self.step((x[i] - x[i - 1]) / 3600., current[i], power[i], 2.);
            }
        } else {
            for i in 1..len {
                self.step((x[i] - x[i - 1]) / 3600., current[i], power[i], 2.);
            }
        }
    }
}

pub fn step_limit(interval_ms: f64) -> f64 {
    if interval_ms.is_finite() && interval_ms > 0. {
        (interval_ms / 1000. * 8.).max(2.)
    } else {
        2.
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Summary<const N: usize = CHANNELS>
where
    [Stats; N]: Default,
{
    pub signals: [Stats; N],
    pub energy: Energy,
}

impl Summary {
    pub fn readings(&self) -> Summary<4> {
        Summary {
            signals: std::array::from_fn(|ch| self.signals[ch]),
            energy: self.energy,
        }
    }
}

#[derive(Clone, Default)]
struct Column {
    constant: f64,
    data: Vec<f64>,
}

impl Column {
    #[inline]
    fn push(&mut self, index: usize, value: f64) {
        if self.data.is_empty() {
            if index == 0 {
                self.constant = value;
                return;
            }
            if value.to_bits() == self.constant.to_bits() {
                return;
            }
            self.data.reserve_exact(PAGE);
            self.data.resize(index, self.constant);
        }
        self.data.push(value);
    }

    #[inline]
    fn get(&self, i: usize) -> f64 {
        if self.data.is_empty() {
            self.constant
        } else {
            self.data[i]
        }
    }

    fn bytes(&self) -> usize {
        self.data.capacity() * size_of::<f64>()
    }
}

/// Also used by the paired eight-channel append benchmark.
#[derive(Clone, Default)]
pub struct Signals {
    columns: [Column; CHANNELS],
    len: usize,
    dense: bool,
}

impl Signals {
    #[inline]
    pub fn push(&mut self, values: Values) {
        assert!(self.len < PAGE);
        // Once every channel has varied, this page can skip constant-column checks.
        if self.dense {
            for (col, v) in self.columns.iter_mut().zip(values) {
                col.data.push(v);
            }
        } else {
            for (col, v) in self.columns.iter_mut().zip(values) {
                col.push(self.len, v);
            }
            self.dense = self.columns.iter().all(|col| !col.data.is_empty());
        }
        self.len += 1;
    }

    #[inline]
    pub fn get(&self, channel: usize, index: usize) -> f64 {
        assert!(index < self.len);
        self.columns[channel].get(index)
    }
}

// A time pixel can cover thousands of scattered samples. Store the original
// double values alongside their positions so a query can skip entire groups
// without fetching two unrelated cache lines per channel for every tile.
#[derive(Clone, Copy)]
struct Peaks {
    low: Values,
    high: Values,
    min: [u16; CHANNELS],
    max: [u16; CHANNELS],
}

impl Default for Peaks {
    fn default() -> Self {
        Self {
            low: [f64::INFINITY; CHANNELS],
            high: [f64::NEG_INFINITY; CHANNELS],
            min: [0; CHANNELS],
            max: [0; CHANNELS],
        }
    }
}

impl Peaks {
    #[inline]
    fn extend(&mut self, ch: usize, low: f64, high: f64, min: u16, max: u16) {
        if low < self.low[ch] {
            self.low[ch] = low;
            self.min[ch] = min;
        }
        if high > self.high[ch] {
            self.high[ch] = high;
            self.max[ch] = max;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Tile {
    peaks: Peaks,
    // One bit per sample detects gaps even between extrema inside one pixel.
    valid: [u32; CHANNELS],
}

#[derive(Clone)]
struct Block {
    x: Vec<f64>,
    wall: Column,
    interval: Column,
    segment: Column,
    magnitude: Column,
    signals: Signals,
    tiles: Vec<Tile>,
    groups: Vec<Peaks>,
    peaks: Peaks,
    missing: [bool; CHANNELS],
}

impl Block {
    fn new() -> Self {
        Self {
            x: Vec::with_capacity(PAGE),
            wall: Column::default(),
            interval: Column::default(),
            segment: Column::default(),
            magnitude: Column::default(),
            signals: Signals::default(),
            tiles: Vec::with_capacity(PAGE / TILE),
            groups: Vec::with_capacity(PAGE / GROUP),
            peaks: Peaks::default(),
            missing: [false; CHANNELS],
        }
    }

    fn finalize_peaks(&mut self) {
        let mut peaks = Peaks::default();
        for group in &self.groups {
            for ch in 0..CHANNELS {
                peaks.extend(
                    ch,
                    group.low[ch],
                    group.high[ch],
                    group.min[ch],
                    group.max[ch],
                );
            }
        }
        self.peaks = peaks;
    }

    fn push(&mut self, p: Point) {
        let i = self.x.len();
        self.x.push(p.x);
        self.wall.push(i, p.wall_ms);
        self.interval.push(i, p.interval_ms);
        self.segment.push(i, p.segment);
        self.magnitude.push(i, p.magnitude);
        self.signals.push(p.values);
        if i.is_multiple_of(TILE) {
            self.tiles.push(Tile::default());
        }
        let tile = self.tiles.last_mut().unwrap();
        for (ch, v) in p.values.into_iter().enumerate() {
            if v.is_finite() {
                tile.peaks.extend(ch, v, v, i as u16, i as u16);
                tile.valid[ch] |= 1 << (i % TILE);
            } else {
                self.missing[ch] = true;
            }
        }
        if i.is_multiple_of(GROUP) {
            self.groups.push(Peaks::default());
        }
        if (i + 1).is_multiple_of(TILE) {
            let group = self.groups.last_mut().unwrap();
            let p = &tile.peaks;
            for ch in 0..CHANNELS {
                group.extend(ch, p.low[ch], p.high[ch], p.min[ch], p.max[ch]);
            }
        }
    }

    fn at(&self, i: usize) -> Point {
        Point {
            x: self.x[i],
            wall_ms: self.wall.get(i),
            values: std::array::from_fn(|ch| self.signals.columns[ch].get(i)),
            interval_ms: self.interval.get(i),
            segment: self.segment.get(i),
            magnitude: self.magnitude.get(i),
        }
    }
}

#[derive(Clone)]
struct TailChunk {
    points: Vec<Point>,
    peaks: Peaks,
    valid: [u32; CHANNELS],
    missing: [bool; CHANNELS],
}

impl TailChunk {
    fn new() -> Self {
        Self {
            points: Vec::with_capacity(TILE),
            peaks: Peaks::default(),
            valid: [0; CHANNELS],
            missing: [false; CHANNELS],
        }
    }

    fn push(&mut self, p: Point) {
        let i = self.points.len();
        self.points.push(p);
        for (ch, v) in p.values.into_iter().enumerate() {
            if v.is_finite() {
                self.peaks.extend(ch, v, v, i as u16, i as u16);
                self.valid[ch] |= 1 << i;
            } else {
                self.missing[ch] = true;
            }
        }
    }

    fn bytes(&self) -> usize {
        self.points.capacity() * size_of::<Point>() + size_of::<Self>()
    }
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Source {
    pub software: String,
    pub devices: String,
    pub points: String,
}

#[derive(Clone, Default)]
pub struct Recording {
    // Arc-wrapped spine makes Recording::clone() O(1) (~3 ns) at 400k-3.6M+ pts.
    blocks: Arc<Vec<Arc<Block>>>,
    // Level-2 extrema summary: 1 Peaks entry per SUPER_BLOCKS (16,384 samples).
    super_peaks: Arc<Vec<Peaks>>,
    // Partial tail page stored as TILE-sized (32-point) chunks so live 1000 Hz
    // snapshots never trigger 176 KiB COW clones of an open 2048-point Block.
    tail: Arc<Vec<Arc<TailChunk>>>,
    len: usize,
    pub summary: Summary,
    pub markers: Arc<BTreeMap<usize, String>>,
    pub source: Source,
    pub has_magnitude: bool,
    pub has_segments: bool,
    pub nominal_ms: f64,
    pub start_ms: f64,
}

impl Recording {
    pub fn markers_mut(&mut self) -> &mut BTreeMap<usize, String> {
        Arc::make_mut(&mut self.markers)
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn buffer_bytes(&self) -> usize {
        let block_bytes: usize = self
            .blocks
            .iter()
            .map(|b| {
                b.x.capacity() * size_of::<f64>()
                    + b.interval.bytes()
                    + b.wall.bytes()
                    + b.segment.bytes()
                    + b.magnitude.bytes()
                    + b.signals.columns.iter().map(Column::bytes).sum::<usize>()
                    + b.tiles.capacity() * size_of::<Tile>()
                    + b.groups.capacity() * size_of::<Peaks>()
            })
            .sum();
        let tail_bytes: usize = self.tail.iter().map(|c| c.bytes()).sum();
        block_bytes + tail_bytes + self.super_peaks.capacity() * size_of::<Peaks>()
    }

    pub fn at(&self, index: usize) -> Point {
        let page = index / PAGE;
        if page < self.blocks.len() {
            self.blocks[page].at(index % PAGE)
        } else {
            let off = index - self.blocks.len() * PAGE;
            self.tail[off / TILE].points[off % TILE]
        }
    }

    pub fn x(&self, index: usize) -> f64 {
        let page = index / PAGE;
        if page < self.blocks.len() {
            self.blocks[page].x[index % PAGE]
        } else {
            let off = index - self.blocks.len() * PAGE;
            self.tail[off / TILE].points[off % TILE].x
        }
    }

    pub fn last_x(&self) -> f64 {
        self.tail
            .last()
            .and_then(|chunk| chunk.points.last())
            .map(|p| p.x)
            .or_else(|| self.blocks.last().and_then(|block| block.x.last()).copied())
            .unwrap_or(0.)
    }

    pub fn push(&mut self, p: Point) {
        debug_assert!(p.x.is_finite() && (self.is_empty() || p.x >= self.last_x()));
        self.append(p);
    }

    fn append(&mut self, p: Point) {
        let i = self.len;
        if i == 0 {
            self.start_ms = p.wall_ms - p.x * 1000.;
            self.nominal_ms = p.interval_ms;
        }
        if i > 0 {
            let (prev_x, prev_seg) = if let Some(chunk) = self.tail.last() {
                let last = chunk.points.last().unwrap();
                (last.x, last.segment)
            } else {
                let prev = self.blocks.last().unwrap();
                (prev.x[PAGE - 1], prev.segment.get(PAGE - 1))
            };
            self.summary.energy.add_point(prev_x, prev_seg, p);
        }
        for (stats, value) in self.summary.signals.iter_mut().zip(p.values) {
            stats.add(value);
        }
        self.has_segments |= p.segment.is_finite();
        self.has_magnitude |= p.magnitude.is_finite();
        let tail_len = i - self.blocks.len() * PAGE;
        let tail = Arc::make_mut(&mut self.tail);
        if tail_len.is_multiple_of(TILE) {
            tail.push(Arc::new(TailChunk::new()));
        }
        Arc::make_mut(tail.last_mut().unwrap()).push(p);
        self.len += 1;
        if self.len.is_multiple_of(PAGE) {
            let mut block = Block::new();
            for chunk in tail.drain(..) {
                for &pt in &chunk.points {
                    block.push(pt);
                }
            }
            block.finalize_peaks();
            let blocks = Arc::make_mut(&mut self.blocks);
            blocks.push(Arc::new(block));
            if blocks.len().is_multiple_of(SUPER_BLOCKS) {
                let start_block = blocks.len() - SUPER_BLOCKS;
                let mut super_peak = Peaks::default();
                for (offset, b) in blocks[start_block..].iter().enumerate() {
                    let base = (offset * PAGE) as u16;
                    let bp = &b.peaks;
                    for ch in 0..CHANNELS {
                        super_peak.extend(
                            ch,
                            bp.low[ch],
                            bp.high[ch],
                            base + bp.min[ch],
                            base + bp.max[ch],
                        );
                    }
                }
                Arc::make_mut(&mut self.super_peaks).push(super_peak);
            }
        }
    }

    fn partition(&self, predicate: impl Fn(f64) -> bool) -> usize {
        let block = self
            .blocks
            .partition_point(|page| predicate(*page.x.last().unwrap()));
        if let Some(b) = self.blocks.get(block) {
            return block * PAGE + b.x.partition_point(|v| predicate(*v));
        }
        let base = self.blocks.len() * PAGE;
        let chunk = self
            .tail
            .partition_point(|c| predicate(c.points.last().unwrap().x));
        self.tail.get(chunk).map_or(self.len, |c| {
            base + chunk * TILE + c.points.partition_point(|p| predicate(p.x))
        })
    }

    pub fn window(&self, start: f64, end: f64) -> Range<usize> {
        if self.is_empty() {
            return 0..0;
        }
        if start <= self.x(0) && end >= self.last_x() {
            return 0..self.len;
        }
        let from = self.partition(|x| x < start);
        from..self.partition(|x| x <= end).max(from)
    }

    pub fn nearest(&self, target: f64) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        if !target.is_finite() || target <= self.x(0) {
            return Some(0);
        }
        // With repeated timestamps the cursor selects the last equal interior sample.
        let hi = self.partition(|x| x <= target);
        if hi == self.len || target - self.x(hi - 1) <= self.x(hi) - target {
            Some(hi - 1)
        } else {
            Some(hi)
        }
    }

    /// The sidebar displays statistics for V, A, W and temperature. The four
    /// signal-line voltages are live readings even when a crop is active.
    pub fn stats(&self, range: Range<usize>) -> Summary<4> {
        if range == (0..self.len) {
            return self.summary.readings();
        }
        let mut result = Summary::default();
        let blocks_end = self.blocks.len() * PAGE;
        let mut start = range.start;
        let block_stop = range.end.min(blocks_end);
        while start < block_stop {
            let page = &self.blocks[start / PAGE];
            let a = start % PAGE;
            let end = block_stop.min(start - a + PAGE);
            let b = end - start + a;
            // Interleave all 4 signals per sample so the CPU executes all four
            // serial f64 sum dependency chains in parallel (4-way ILP) while
            // keeping the exact original addition order per signal.
            let c0 = &page.signals.columns[0];
            let c1 = &page.signals.columns[1];
            let c2 = &page.signals.columns[2];
            let c3 = &page.signals.columns[3];
            if !c0.data.is_empty()
                && !c1.data.is_empty()
                && !c2.data.is_empty()
                && !c3.data.is_empty()
            {
                let (s0, s1, s2, s3) = (
                    &c0.data[a..b],
                    &c1.data[a..b],
                    &c2.data[a..b],
                    &c3.data[a..b],
                );
                let [r0, r1, r2, r3] = &mut result.signals;
                if !page.missing[0] && !page.missing[1] && !page.missing[2] && !page.missing[3] {
                    for i in 0..s0.len() {
                        let (v0, v1, v2, v3) = (s0[i], s1[i], s2[i], s3[i]);
                        if v0 < r0.min {
                            r0.min = v0;
                        }
                        if v0 > r0.max {
                            r0.max = v0;
                        }
                        r0.sum += v0;
                        if v1 < r1.min {
                            r1.min = v1;
                        }
                        if v1 > r1.max {
                            r1.max = v1;
                        }
                        r1.sum += v1;
                        if v2 < r2.min {
                            r2.min = v2;
                        }
                        if v2 > r2.max {
                            r2.max = v2;
                        }
                        r2.sum += v2;
                        if v3 < r3.min {
                            r3.min = v3;
                        }
                        if v3 > r3.max {
                            r3.max = v3;
                        }
                        r3.sum += v3;
                    }
                    let n = s0.len();
                    r0.count += n;
                    r1.count += n;
                    r2.count += n;
                    r3.count += n;
                } else {
                    for i in 0..s0.len() {
                        r0.add(s0[i]);
                        r1.add(s1[i]);
                        r2.add(s2[i]);
                        r3.add(s3[i]);
                    }
                }
            } else {
                for i in a..b {
                    for (stat, column) in result.signals.iter_mut().zip(&page.signals.columns) {
                        stat.add(column.get(i));
                    }
                }
            }
            let current = &page.signals.columns[1];
            let power = &page.signals.columns[2];
            let fast = page.interval.data.is_empty()
                && step_limit(page.interval.constant) == 2.
                && page.magnitude.data.is_empty()
                && !page.magnitude.constant.is_finite()
                && !current.data.is_empty()
                && !power.data.is_empty();
            // Account for the step across pages exactly once, before folding this block.
            if start > range.start {
                let prev = self.at(start - 1);
                result.energy.add_point(prev.x, prev.segment, page.at(a));
            }
            if fast {
                let segments = (!page.segment.data.is_empty()).then(|| &page.segment.data[a..b]);
                result.energy.add_columns(
                    &page.x[a..b],
                    &current.data[a..b],
                    &power.data[a..b],
                    segments,
                );
            } else {
                for i in a + 1..b {
                    let segment = page.segment.get(i);
                    if segment.is_finite() && segment != page.segment.get(i - 1) {
                        continue;
                    }
                    result.energy.step(
                        (page.x[i] - page.x[i - 1]) / 3600.,
                        current_magnitude(current.get(i), page.magnitude.get(i)),
                        power.get(i),
                        step_limit(page.interval.get(i)),
                    );
                }
            }
            start = end;
        }
        if start < range.end {
            let mut prev = (start > range.start).then(|| self.at(start - 1));
            while start < range.end {
                let off = start - blocks_end;
                let chunk_idx = off / TILE;
                let chunk_base = blocks_end + chunk_idx * TILE;
                let chunk = &self.tail[chunk_idx];
                let end = range.end.min(chunk_base + chunk.points.len());
                for &p in &chunk.points[start - chunk_base..end - chunk_base] {
                    for ch in 0..4 {
                        result.signals[ch].add(p.values[ch]);
                    }
                    if let Some(before) = prev {
                        result.energy.add_point(before.x, before.segment, p);
                    }
                    prev = Some(p);
                }
                start = end;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64) -> Point {
        Point {
            x,
            wall_ms: x * 1000.,
            values: [5., -2., 10., f64::NAN, 0., 0., 0., 0.],
            interval_ms: 10.,
            segment: 1.,
            magnitude: f64::NAN,
        }
    }

    #[test]
    fn constant_columns_keep_signed_zero_and_nan_payloads_when_snapshots_diverge() {
        let mut data = Recording::default();
        for i in 0..PAGE + 1 {
            data.push(point(i as f64));
        }
        let snapshot = data.clone();
        let mut row = point(PAGE as f64);
        row.values[3] = f64::from_bits(f64::NAN.to_bits() | 7);
        row.values[4] = -0.;
        data.push(row);
        data.markers_mut().insert(PAGE, "later".into());
        assert_eq!(snapshot.len(), PAGE + 1);
        assert!(snapshot.markers.is_empty());
        assert_eq!(snapshot.at(PAGE).values[4].to_bits(), 0_f64.to_bits());
        assert_eq!(data.at(PAGE).values[3].to_bits(), f64::NAN.to_bits());
        assert_eq!(
            data.at(PAGE + 1).values.map(f64::to_bits),
            row.values.map(f64::to_bits)
        );
        assert_eq!(data.window(row.x, row.x), PAGE..PAGE + 2);
        assert_eq!(data.nearest(row.x), Some(PAGE + 1));
    }

    #[test]
    fn cropped_energy_obeys_per_sample_rate_and_boundaries_across_pages() {
        let mut data = Recording::default();
        for _ in 0..PAGE - 1 {
            data.push(point(0.));
        }
        for (x, rate, segment) in [
            (0., 10., 1.),
            (5., 5000., 1.),
            (10., 10., 1.), // Too long at the new cadence.
            (11., 10., 2.), // First point after a pause.
            (12., 10., 2.),
            (13., 10., f64::NAN), // Older rows with no segment id.
            (55., 5000., f64::NAN),
        ] {
            data.push(Point {
                interval_ms: rate,
                segment,
                ..point(x)
            });
        }
        let all = data.stats(PAGE - 1..data.len());
        assert_eq!(all.energy, data.summary.energy);
        assert_eq!(all.signals[3].count, 0);
        assert_eq!(all.signals[1].mean(), -2.);
        assert!((all.energy.wh - 70. / 3600.).abs() < 1e-12);
        assert!((data.stats(PAGE..data.len()).energy.mah - 4000. / 3600.).abs() < 1e-12);
        assert_eq!(data.stats(PAGE - 1..PAGE).energy, Energy::default());
    }
}
