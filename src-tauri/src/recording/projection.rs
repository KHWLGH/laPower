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

struct Extrema {
    low: (f64, usize),
    high: (f64, usize),
}

impl Extrema {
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
    fn extrema(&self, ch: usize, range: Range<usize>) -> Extrema {
        let mut result = Extrema::empty(range.start);
        let mut start = range.start;
        while start < range.end {
            let base = start / PAGE * PAGE;
            let block = &self.blocks[start / PAGE];
            let col = &block.signals.columns[ch];
            let end = range.end.min(base + PAGE);
            if col.data.is_empty() {
                result.accept(col.constant, start);
            } else {
                let edge = start.next_multiple_of(TILE).min(end);
                for i in start..edge {
                    result.accept(col.data[i - base], i);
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
                    if peaks.low[ch] < result.low.0 {
                        result.low = (peaks.low[ch], base + peaks.min[ch] as usize);
                    }
                    if peaks.high[ch] > result.high.0 {
                        result.high = (peaks.high[ch], base + peaks.max[ch] as usize);
                    }
                }
                while i < end {
                    result.accept(col.data[i - base], i);
                    i += 1;
                }
            }
            start = end;
        }
        result
    }

    #[inline]
    fn finite_between(&self, ch: usize, mut start: usize, end: usize) -> bool {
        while start < end {
            let block = &self.blocks[start / PAGE];
            if !block.missing[ch] {
                start += PAGE - start % PAGE;
                continue;
            }
            let valid = block.tiles[(start % PAGE) / TILE].valid[ch];
            let count = (end - start).min(TILE - start % TILE);
            let mask = (u32::MAX >> (TILE - count)) << (start % TILE);
            if valid & mask != mask {
                return false;
            }
            start += count;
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
        if start > 0 {
            self.add_point(data, start - 1, visible);
        }
        if raw {
            for i in start..stop {
                self.add_point(data, i, visible);
            }
        } else {
            for pixel in columns {
                if start == stop {
                    break;
                }
                let end = boundary(pixel + 1);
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
        for i in 0..PAGE * 3 + 7 {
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
