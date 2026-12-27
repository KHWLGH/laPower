// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Time-domain M4. A vertex always refers to a real source sample.
//! Keep both endpoints and the earliest extrema in ascending source order.
use super::{Recording, CHANNELS, GROUP, PAGE, TILE};
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub connect: bool,
}

#[derive(Default)]
pub struct Projection {
    pub lines: [Vec<Vertex>; CHANNELS],
}

#[derive(Clone, Copy)]
struct Extrema {
    low: (f64, usize),
    high: (f64, usize),
}

impl Extrema {
    #[inline]
    fn empty(start: usize) -> Self {
        Self {
            low: (f64::INFINITY, start),
            high: (f64::NEG_INFINITY, start),
        }
    }

    #[inline]
    fn accept(&mut self, value: f64, index: usize) {
        if value.is_finite() {
            if value < self.low.0 {
                self.low = (value, index);
            }
            if value > self.high.0 {
                self.high = (value, index);
            }
        }
    }
}

impl Recording {
    #[inline]
    fn partition_from(&self, from: usize, limit: usize, cut: f64) -> usize {
        if from >= limit {
            return limit;
        }
        let mut block_idx = from / PAGE;
        let limit_block = (limit - 1) / PAGE;
        let block = &self.blocks[block_idx];
        let local_start = from % PAGE;
        let local_end = if block_idx == limit_block {
            limit - block_idx * PAGE
        } else {
            block.x.len()
        };
        if block.x[local_end - 1] >= cut {
            return from + block.x[local_start..local_end].partition_point(|&v| v < cut);
        }
        if block_idx == limit_block {
            return limit;
        }
        block_idx += 1;
        let next = &self.blocks[block_idx];
        let next_end = if block_idx == limit_block {
            limit - block_idx * PAGE
        } else {
            next.x.len()
        };
        if next.x[next_end - 1] >= cut {
            return block_idx * PAGE + next.x[..next_end].partition_point(|&v| v < cut);
        }
        if block_idx == limit_block {
            return limit;
        }
        let search = &self.blocks[block_idx + 1..=limit_block];
        let rel = search.partition_point(|page| *page.x.last().unwrap() < cut);
        let target_block = block_idx + 1 + rel;
        if target_block > limit_block {
            return limit;
        }
        let target = &self.blocks[target_block];
        let target_end = if target_block == limit_block {
            limit - target_block * PAGE
        } else {
            target.x.len()
        };
        target_block * PAGE + target.x[..target_end].partition_point(|&v| v < cut)
    }

    fn extrema(&self, ch: usize, range: Range<usize>) -> Extrema {
        let mut result = Extrema::empty(range.start);
        let mut start = range.start;
        while start < range.end {
            let page_idx = start / PAGE;
            let base = page_idx * PAGE;
            let block = &self.blocks[page_idx];
            let col = &block.signals.columns[ch];
            let end = range.end.min(base + PAGE);
            if col.data.is_empty() {
                result.accept(col.constant, start);
            } else {
                let data = &col.data;
                let edge = start.next_multiple_of(TILE).min(end);
                if edge + TILE > end {
                    for (offset, &v) in data[start - base..end - base].iter().enumerate() {
                        result.accept(v, start + offset);
                    }
                } else {
                    if start < edge {
                        for (offset, &v) in data[start - base..edge - base].iter().enumerate() {
                            result.accept(v, start + offset);
                        }
                    }
                    let mut i = edge;
                    while i + TILE <= end {
                        let peaks = if i.is_multiple_of(GROUP) && i + GROUP <= end {
                            let group = &block.groups[(i - base) / GROUP];
                            i += GROUP;
                            group
                        } else {
                            let tile = &block.tiles[(i - base) / TILE];
                            i += TILE;
                            &tile.peaks
                        };
                        let low = peaks.low[ch];
                        if low < result.low.0 {
                            result.low = (low, base + peaks.min[ch] as usize);
                        }
                        let high = peaks.high[ch];
                        if high > result.high.0 {
                            result.high = (high, base + peaks.max[ch] as usize);
                        }
                    }
                    if i < end {
                        for (offset, &v) in data[i - base..end - base].iter().enumerate() {
                            result.accept(v, i + offset);
                        }
                    }
                }
            }
            start = end;
        }
        result
    }

    #[inline]
    fn finite_between(&self, ch: usize, mut start: usize, end: usize) -> bool {
        while start < end {
            let page_idx = start / PAGE;
            let base = page_idx * PAGE;
            let block = &self.blocks[page_idx];
            let page_end = end.min(base + PAGE);
            if !block.missing[ch] {
                start = page_end;
                continue;
            }
            let mut local = start - base;
            let local_end = page_end - base;
            let tiles = &block.tiles;
            let rem = local & (TILE - 1);
            if rem != 0 {
                let count = (local_end - local).min(TILE - rem);
                let mask = (u32::MAX >> (TILE - count)) << rem;
                if tiles[local / TILE].valid[ch] & mask != mask {
                    return false;
                }
                local += count;
            }
            while local + TILE <= local_end {
                if tiles[local / TILE].valid[ch] != u32::MAX {
                    return false;
                }
                local += TILE;
            }
            if local < local_end {
                let count = local_end - local;
                let mask = u32::MAX >> (TILE - count);
                if tiles[local / TILE].valid[ch] & mask != mask {
                    return false;
                }
            }
            start = page_end;
        }
        true
    }
}

impl Projection {
    pub fn update(
        &mut self,
        data: &Recording,
        left: f64,
        right: f64,
        pixels: usize,
        visible: [bool; CHANNELS],
    ) {
        self.update_columns(data, left..right, pixels, 0..pixels, visible);
    }

    pub(super) fn update_columns(
        &mut self,
        data: &Recording,
        time: Range<f64>,
        pixels: usize,
        columns: Range<usize>,
        visible: [bool; CHANNELS],
    ) {
        let left = time.start;
        let right = time.end;
        for line in &mut self.lines {
            line.clear();
        }
        if data.is_empty() || pixels == 0 || left > right {
            return;
        }
        let range = data.window(left, right);
        let raw = range.len() <= pixels.saturating_mul(4).min(16_384);
        // Every strip uses the same pixel grid and raw/M4 decision. Share the
        // adjacent sample so connecting strokes cross a strip edge exactly once.
        let boundary = |column| {
            if column == pixels {
                return range.end;
            }
            let cut = left + (right - left) * column as f64 / pixels as f64;
            data.partition(|x| x < cut).min(range.end)
        };
        let mut start = boundary(columns.start);
        let stop = boundary(columns.end);
        let reserve = if raw {
            stop.saturating_sub(start) + 2
        } else {
            columns.len().saturating_mul(4) + 2
        };
        for (ch, line) in self.lines.iter_mut().enumerate() {
            if visible[ch] && line.capacity() < reserve {
                line.reserve(reserve - line.capacity());
            }
        }
        if start > 0 {
            self.add_point(data, start - 1, visible);
        }
        if raw {
            for i in start..stop {
                self.add_point(data, i, visible);
            }
        } else {
            let span = right - left;
            for pixel in columns {
                if start == stop {
                    break;
                }
                let next_col = pixel + 1;
                let end = if next_col == pixels {
                    stop
                } else {
                    let cut = left + span * next_col as f64 / pixels as f64;
                    data.partition_from(start, stop, cut)
                };
                if end > start {
                    self.add_bucket(data, start..end, visible);
                    start = end;
                }
            }
        }
        if stop < data.len() {
            self.add_point(data, stop, visible);
        }
    }

    #[inline]
    fn add_point(&mut self, data: &Recording, i: usize, visible: [bool; CHANNELS]) {
        for (ch, line) in self.lines.iter_mut().enumerate() {
            if visible[ch] {
                append(line, data, ch, i);
            }
        }
    }

    fn add_bucket(&mut self, data: &Recording, range: Range<usize>, visible: [bool; CHANNELS]) {
        for (ch, line) in self.lines.iter_mut().enumerate() {
            if !visible[ch] {
                continue;
            }
            let ex = data.extrema(ch, range.clone());
            let (a, b) = (ex.low.1, ex.high.1);
            let mut previous = None;
            for i in [range.start, a.min(b), a.max(b), range.end - 1] {
                if previous != Some(i) {
                    append(line, data, ch, i);
                    previous = Some(i);
                }
            }
        }
    }
}

#[inline]
fn append(line: &mut Vec<Vertex>, data: &Recording, ch: usize, index: usize) {
    let block = &data.blocks[index / PAGE];
    let i = index % PAGE;
    let y = block.signals.columns[ch].get(i);
    let connect = y.is_finite()
        && line.last().is_some_and(|last| {
            last.y.is_finite() && data.finite_between(ch, last.index + 1, index)
        });
    line.push(Vertex {
        index,
        x: block.x[i],
        y,
        connect,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::Point;

    #[test]
    fn dense_projection_keeps_first_ties_gaps_and_page_boundaries() {
        let mut data = Recording::default();
        for i in 0..12_295 {
            let value = match i {
                3 | 4 => 8.,
                26 | 138 | 4096 | 8190 => f64::NAN,
                612 | 613 => -8.,
                _ => ((i * 101) % 31) as f64 / 5.,
            };
            data.push(Point {
                x: i as f64,
                values: [value; 8],
                wall_ms: 0.,
                interval_ms: 1.,
                segment: 1.,
                magnitude: f64::NAN,
            });
        }
        let mut projection = Projection::default();
        let visible = [true, false, false, false, false, false, false, false];
        projection.update(&data, 0., 12000., 12, visible);
        assert!(projection.lines[1].is_empty());
        let line = &projection.lines[0];
        assert_eq!(
            line.iter().take(4).map(|p| p.index).collect::<Vec<_>>(),
            [0, 3, 612, 999]
        );
        for pair in line.windows(2) {
            assert!(pair[0].index < pair[1].index);
            assert_eq!(
                pair[1].connect,
                (pair[0].index..=pair[1].index).all(|i| data.at(i).values[0].is_finite())
            );
        }
        assert_eq!(data.nearest(4095.5), Some(4095));
        projection.update(&data, 4093., 4098., 64, visible);
        assert_eq!(
            projection.lines[0]
                .iter()
                .map(|v| v.index)
                .collect::<Vec<_>>(),
            (4092..=4099).collect::<Vec<_>>()
        );
    }
}
