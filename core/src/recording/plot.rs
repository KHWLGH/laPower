// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Rasterize the time-ordered traces to a single transparent BGRA layer. Grid,
//! labels, cursor and selection are drawn separately, so hovering can reuse it.
use super::{Projection, Recording, Vertex, CHANNELS};
use rayon::prelude::*;
use std::sync::{mpsc, Arc, LazyLock};

const STRIPS: usize = 4;
// Keep frame work bounded even on many-core desktops. A system unable to
// create workers can still render the same pixels on the calling thread.
static WORKERS: LazyLock<Option<rayon::ThreadPool>> = LazyLock::new(|| {
    let available = std::thread::available_parallelism().map_or(1, usize::from);
    if available < 2 {
        return None;
    }
    rayon::ThreadPoolBuilder::new()
        .num_threads(available.min(STRIPS))
        .thread_name(|i| format!("lapower-plot-{i}"))
        .build()
        .ok()
});

pub type Color = [u8; 4];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Trace {
    pub min: f64,
    pub max: f64,
    pub width: f32,
    pub color: Color,
    pub fill: u8,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plot {
    pub width: usize,
    pub height: usize,
    pub start: f64,
    pub end: f64,
    pub traces: [Trace; CHANNELS],
}

#[derive(Default)]
pub struct Painter {
    strips: [Strip; STRIPS],
    #[cfg(feature = "bench-window")]
    pub raster_time: std::time::Duration,
}

pub struct Pending {
    plot: Plot,
    result: mpsc::Receiver<(Painter, Vec<u8>)>,
}

impl Pending {
    pub fn finish(self, plot: &Plot, painter: &mut Painter) -> Option<Vec<u8>> {
        if *plot != self.plot {
            return None;
        }
        let (reused, pixels) = self.result.recv().ok()?;
        *painter = reused;
        Some(pixels)
    }
}

#[derive(Default)]
struct Strip {
    projection: Projection,
    curve: Vec<u32>,
    coverage: Vec<Span>,
}

#[derive(Clone, Copy, Default)]
struct Span {
    top: f32,
    bottom: f32,
    opacity: f32,
}

#[inline]
fn over(base: Color, color: Color, alpha: u8) -> Color {
    if alpha == 0 {
        return base;
    }
    if base[3] == 0 || alpha == u8::MAX {
        return [color[0], color[1], color[2], alpha];
    }
    if base[3] == u8::MAX {
        let inv = 255 - u32::from(alpha);
        let a = u32::from(alpha);
        return [
            ((u32::from(base[0]) * inv + u32::from(color[0]) * a) / 255) as u8,
            ((u32::from(base[1]) * inv + u32::from(color[1]) * a) / 255) as u8,
            ((u32::from(base[2]) * inv + u32::from(color[2]) * a) / 255) as u8,
            u8::MAX,
        ];
    }
    let below = (255 - u32::from(alpha)) * u32::from(base[3]);
    let above = u32::from(alpha) * 255;
    let total = below + above;
    // Exact Q40 reciprocal: num <= 255 * total <= 16_581_375 < 2^24, so
    // num * (total - 1) / (total * 2^40) < 1 / 65025 <= 1 / total, guaranteeing
    // ((num * recip) >> 40) == num / total for every 8-bit input.
    let recip = (1u64 << 40).div_ceil(u64::from(total));
    let component = |i: usize| {
        let num = u64::from(u32::from(base[i]) * below + u32::from(color[i]) * above);
        ((num * recip) >> 40) as u8
    };
    [
        component(0),
        component(1),
        component(2),
        ((total + 127) / 255) as u8,
    ]
}

struct Layer<'a> {
    plot: &'a Plot,
    rows: Vec<&'a mut [Color]>,
    left: usize,
    width: usize,
}

impl Layer<'_> {
    #[inline]
    fn span(&mut self, x: usize, band: Span, color: Color) {
        let top = band.top.max(0.);
        let bottom = band.bottom.min(self.plot.height as f32);
        if top >= bottom {
            return;
        }
        let start = top as usize;
        let end = bottom.ceil() as usize;
        let output = &mut self.rows[start..end];
        let opacity = band.opacity * 255.;
        if start + 1 == end {
            let alpha = (opacity * (bottom - top)) as u8;
            if alpha > 0 {
                output[0][x] = over(output[0][x], color, alpha);
            }
            return;
        }
        let top_alpha = (opacity * (1. - (top - start as f32))) as u8;
        if top_alpha > 0 {
            output[0][x] = over(output[0][x], color, top_alpha);
        }
        let last = output.len() - 1;
        if last > 1 {
            if band.opacity >= 1. {
                for row in &mut output[1..last] {
                    row[x] = color;
                }
            } else {
                // Adjacent pixels along a steep stroke often cover the same shade.
                // Reuse the exact blend until the underlying BGRA value changes.
                let alpha = opacity as u8;
                if alpha > 0 {
                    let mut previous = [0; 4];
                    let mut blended = [color[0], color[1], color[2], alpha];
                    for row in &mut output[1..last] {
                        let cur = row[x];
                        if cur != previous {
                            previous = cur;
                            blended = over(cur, color, alpha);
                        }
                        row[x] = blended;
                    }
                }
            }
        }
        let bot_alpha = (opacity * (bottom - (end - 1) as f32)) as u8;
        if bot_alpha > 0 {
            output[last][x] = over(output[last][x], color, bot_alpha);
        }
    }

    fn stroke(&mut self, points: &[Vertex], trace: Trace, spans: &mut [Span]) {
        let (width, height) = (self.width, self.plot.height);
        let scale_x = self.plot.width as f64 / (self.plot.end - self.plot.start);
        let scale_y = height as f64 / (trace.max - trace.min);
        let radius = trace.width / 2.;
        let mut last = (0., 0.);
        let mut previous = false;
        for (i, v) in points.iter().enumerate() {
            if !v.y.is_finite() {
                continue;
            }
            let x = ((v.x - self.plot.start) * scale_x) as f32;
            let y = ((trace.max - v.y) * scale_y) as f32;
            if !v.connect && points.get(i + 1).is_some_and(|next| next.connect) {
                last = (x, y);
                previous = true;
                continue;
            }
            let (x0, y0) = if v.connect && previous { last } else { (x, y) };
            last = (x, y);
            previous = true;
            let begin = ((x0 - radius) as usize)
                .saturating_sub(self.left)
                .min(width);
            let stop = ((x + radius).ceil() as usize)
                .saturating_sub(self.left)
                .min(width);
            if begin >= stop {
                continue;
            }
            let dx = x - x0;
            let ymin = y.min(y0) - radius;
            let ymax = y.max(y0) + radius;
            if dx < 0.001 {
                for (offset, slot) in spans[begin..stop].iter_mut().enumerate() {
                    let column = begin + offset;
                    let center = (column + self.left) as f32 + 0.5;
                    let distance = (x0 - center).max(center - x).max(0.);
                    let opacity = (0.5 + radius - distance).clamp(0., 1.);
                    if opacity == 0. {
                        continue;
                    }
                    // Coalesce coincident segments inside a physical pixel. Missing
                    // samples already split the polyline in the projection.
                    if slot.opacity > 0. && slot.bottom >= ymin && ymax >= slot.top {
                        slot.top = slot.top.min(ymin);
                        slot.bottom = slot.bottom.max(ymax);
                        slot.opacity = slot.opacity.max(opacity);
                    } else {
                        if slot.opacity > 0. {
                            self.span(column, *slot, trace.color);
                        }
                        *slot = Span {
                            top: ymin,
                            bottom: ymax,
                            opacity,
                        };
                    }
                }
            } else {
                let slope = (y - y0) / dx;
                let half = radius * (1. + slope * slope).sqrt();
                for (offset, slot) in spans[begin..stop].iter_mut().enumerate() {
                    let column = begin + offset;
                    let center = (column + self.left) as f32 + 0.5;
                    let distance = (x0 - center).max(center - x).max(0.);
                    let opacity = (0.5 + radius - distance).clamp(0., 1.);
                    if opacity == 0. {
                        continue;
                    }
                    let line_y = y0 + (center - x0).clamp(0., dx) * slope;
                    let top = (line_y - half).max(ymin);
                    let bottom = (line_y + half).min(ymax);
                    if slot.opacity > 0. && slot.bottom >= top && bottom >= slot.top {
                        slot.top = slot.top.min(top);
                        slot.bottom = slot.bottom.max(bottom);
                        slot.opacity = slot.opacity.max(opacity);
                    } else {
                        if slot.opacity > 0. {
                            self.span(column, *slot, trace.color);
                        }
                        *slot = Span {
                            top,
                            bottom,
                            opacity,
                        };
                    }
                }
            }
        }
        for (column, slot) in spans.iter_mut().enumerate() {
            if slot.opacity > 0. {
                self.span(column, *slot, trace.color);
                *slot = Span::default();
            }
        }
    }

    #[inline]
    fn fill_run(
        rows: &mut [&mut [Color]],
        cols: std::ops::Range<usize>,
        lut: &[u8],
        lut_color: &[Color],
        color: Color,
        first_fill: bool,
        reverse: bool,
    ) {
        let (x0, x1) = (cols.start, cols.end);
        if first_fill {
            if x1 - x0 == 1 {
                if reverse {
                    for (row, &px_color) in rows.iter_mut().zip(lut_color.iter().rev()) {
                        row[x0] = px_color;
                    }
                } else {
                    for (row, &px_color) in rows.iter_mut().zip(lut_color) {
                        row[x0] = px_color;
                    }
                }
            } else if reverse {
                for (row, &px_color) in rows.iter_mut().zip(lut_color.iter().rev()) {
                    row[x0..x1].fill(px_color);
                }
            } else {
                for (row, &px_color) in rows.iter_mut().zip(lut_color) {
                    row[x0..x1].fill(px_color);
                }
            }
        } else if x1 - x0 == 1 {
            if reverse {
                for (row, (&alpha, &px_color)) in rows
                    .iter_mut()
                    .zip(lut.iter().rev().zip(lut_color.iter().rev()))
                {
                    let cur = row[x0];
                    row[x0] = if cur[3] == 0 {
                        px_color
                    } else {
                        over(cur, color, alpha)
                    };
                }
            } else {
                for (row, (&alpha, &px_color)) in rows.iter_mut().zip(lut.iter().zip(lut_color)) {
                    let cur = row[x0];
                    row[x0] = if cur[3] == 0 {
                        px_color
                    } else {
                        over(cur, color, alpha)
                    };
                }
            }
        } else if reverse {
            for (row, (&alpha, &px_color)) in rows
                .iter_mut()
                .zip(lut.iter().rev().zip(lut_color.iter().rev()))
            {
                let mut prev = [0; 4];
                let mut blended = px_color;
                for px in &mut row[x0..x1] {
                    let cur = *px;
                    if cur != prev {
                        prev = cur;
                        blended = if cur[3] == 0 {
                            px_color
                        } else {
                            over(cur, color, alpha)
                        };
                    }
                    *px = blended;
                }
            }
        } else {
            for (row, (&alpha, &px_color)) in rows.iter_mut().zip(lut.iter().zip(lut_color)) {
                let mut prev = [0; 4];
                let mut blended = px_color;
                for px in &mut row[x0..x1] {
                    let cur = *px;
                    if cur != prev {
                        prev = cur;
                        blended = if cur[3] == 0 {
                            px_color
                        } else {
                            over(cur, color, alpha)
                        };
                    }
                    *px = blended;
                }
            }
        }
    }

    fn fill(&mut self, projection: &Projection, curve: &mut Vec<u32>) {
        let width = self.width;
        let height = self.plot.height;
        if width == 0 || height == 0 {
            return;
        }
        let active_fills = self.plot.traces[..4]
            .iter()
            .filter(|t| t.fill > 0 && t.width > 0. && t.max > t.min)
            .count();
        if active_fills == 0 {
            return;
        }
        // Automatically attenuate gradient peak when multiple filled channels are
        // active so overlapping fills never stack into mud over D+/D-/CC traces.
        let multi = 1. / (active_fills as f32).sqrt();
        // FabFilter-style vertical fade skirt immediately beneath each trace,
        // decaying smoothly to 0% well before the lower signal region.
        let band = (if height <= 96 {
            (height as f32 * 0.55).round()
        } else {
            (height as f32 * 0.28).round()
        } as usize)
            .clamp(16, 112)
            .min(height);
        let mut lut = [0u8; 112];
        let mut lut_color = [[0u8; 4]; 112];
        let scale_x = self.plot.width as f64 / (self.plot.end - self.plot.start);
        let y_max = height as isize;
        curve.resize(width, u32::MAX);
        let mut first_fill = true;

        for (i, trace) in self.plot.traces[..4].iter().enumerate() {
            let line = &projection.lines[i];
            if trace.fill == 0 || trace.width <= 0. || trace.max <= trace.min || line.len() < 2 {
                continue;
            }
            let peak = f32::from(trace.fill) * multi;
            let inv_band = 1. / band as f32;
            let color = trace.color;
            let mut effective_band = 0;
            for d in 0..band {
                let falloff = 1. - d as f32 * inv_band;
                let alpha = (peak * falloff * falloff).round().clamp(0., 255.) as u8;
                lut[d] = alpha;
                lut_color[d] = [color[0], color[1], color[2], alpha];
                if alpha > 0 {
                    effective_band = d + 1;
                }
            }
            if effective_band == 0 {
                continue;
            }
            let scale_y = height as f64 / (trace.max - trace.min);
            let zero = ((trace.max * scale_y).round() as isize).clamp(0, y_max) as usize;
            curve.fill(u32::MAX);
            let mut has_curve = false;
            let mut prev_x = (line[0].x - self.plot.start) * scale_x;
            let mut prev_y = (trace.max - line[0].y) * scale_y;
            for pair in line.windows(2) {
                let b = pair[1];
                let x0 = prev_x;
                let y0 = prev_y;
                let x1 = (b.x - self.plot.start) * scale_x;
                let y1 = (trace.max - b.y) * scale_y;
                prev_x = x1;
                prev_y = y1;
                if !b.connect {
                    continue;
                }
                let begin = (x0.round() as usize).saturating_sub(self.left).min(width);
                let end = (x1.round() as usize).saturating_sub(self.left).min(width);
                if begin >= end {
                    continue;
                }
                let dy_dx = (y1 - y0) / (x1 - x0);
                let y_start = y0 + ((begin + self.left) as f64 + 0.5 - x0) * dy_dx;
                for (offset, slot) in curve[begin..end].iter_mut().enumerate() {
                    let y = ((y_start + offset as f64 * dy_dx).round() as isize).clamp(0, y_max)
                        as usize;
                    if *slot == u32::MAX || y.abs_diff(zero) > (*slot as usize).abs_diff(zero) {
                        *slot = y as u32;
                    }
                }
                has_curve = true;
            }
            if !has_curve {
                continue;
            }
            // Coalesce adjacent columns sharing the same curve row into runs and
            // touch strictly the non-zero vertical alpha horizon of each run.
            let mut wrote = false;
            let mut x = 0;
            while x < width {
                let raw = curve[x];
                let mut end_x = x + 1;
                while end_x < width && curve[end_x] == raw {
                    end_x += 1;
                }
                if raw != u32::MAX {
                    let cy = raw as usize;
                    if cy < zero {
                        let y_bot = (cy + effective_band).min(zero);
                        if cy < y_bot {
                            let len = y_bot - cy;
                            Self::fill_run(
                                &mut self.rows[cy..y_bot],
                                x..end_x,
                                &lut[..len],
                                &lut_color[..len],
                                color,
                                first_fill,
                                false,
                            );
                            wrote = true;
                        }
                    } else if cy > zero {
                        let y_top = cy.saturating_sub(effective_band).max(zero);
                        if y_top < cy {
                            let len = cy - y_top;
                            Self::fill_run(
                                &mut self.rows[y_top..cy],
                                x..end_x,
                                &lut[..len],
                                &lut_color[..len],
                                color,
                                first_fill,
                                true,
                            );
                            wrote = true;
                        }
                    }
                }
                x = end_x;
            }
            if wrote {
                first_fill = false;
            }
        }
    }
}

impl Strip {
    fn render(&mut self, data: &Recording, mut layer: Layer<'_>) {
        let plot = layer.plot;
        let visible = plot.traces.map(|t| t.width > 0. && t.max > t.min);
        let radius = plot
            .traces
            .iter()
            .map(|trace| trace.width)
            .fold(0., f32::max)
            * 0.5;
        let pad = radius.ceil() as usize + 1;
        let columns =
            layer.left.saturating_sub(pad)..(layer.left + layer.width + pad).min(plot.width);
        self.projection
            .update_columns(data, plot.start..plot.end, plot.width, columns, visible);
        if plot.traces[..4].iter().any(|t| t.fill > 0) {
            layer.fill(&self.projection, &mut self.curve);
        }
        self.coverage.resize(layer.width, Span::default());
        for (trace, points) in plot.traces.iter().zip(&self.projection.lines) {
            if !points.is_empty() {
                layer.stroke(points, *trace, &mut self.coverage);
            }
        }
    }
}

impl Plot {
    fn pool(&self) -> Option<&'static rayon::ThreadPool> {
        if self.width * self.height < 240_000 {
            return None;
        }
        WORKERS.as_ref()
    }
}

impl Painter {
    // Run on the same bounded pool used for strips. The worker only owns the
    // frame's immutable recording and scratch buffers. It never calls the UI.
    pub fn prepare(&mut self, data: Arc<Recording>, plot: Plot) -> Option<Pending> {
        let pool = plot.pool()?;
        let mut painter = std::mem::take(self);
        let (send, result) = mpsc::sync_channel(1);
        pool.spawn(move || {
            let pixels = painter.render(&data, &plot);
            let _ = send.send((painter, pixels));
        });
        Some(Pending { plot, result })
    }

    pub fn render(&mut self, data: &Recording, plot: &Plot) -> Vec<u8> {
        #[cfg(feature = "bench-window")]
        let start = std::time::Instant::now();
        let count = plot.width * plot.height;
        if count == 0 || plot.end <= plot.start {
            return Vec::new();
        }
        let mut pixels = vec![[0; 4]; count];
        let pool = plot.pool();
        let workers = pool.map_or(1, rayon::ThreadPool::current_num_threads);
        // Align strip width to 16 pixels (64-byte cache line) so adjacent
        // worker threads never false-share cache lines at strip boundaries.
        let stride = if workers > 1 {
            plot.width.div_ceil(workers).next_multiple_of(16)
        } else {
            plot.width
        };
        let mut layers: Vec<_> = (0..plot.width)
            .step_by(stride)
            .map(|left| Layer {
                plot,
                left,
                width: stride.min(plot.width - left),
                rows: Vec::with_capacity(plot.height),
            })
            .collect();
        // Split rows into disjoint slices of the final texture. Workers draw
        // all channels in order into their own columns without a merge pass.
        for row in pixels.chunks_exact_mut(plot.width) {
            for (layer, slice) in layers.iter_mut().zip(row.chunks_mut(stride)) {
                layer.rows.push(slice);
            }
        }
        if let Some(pool) = pool {
            pool.install(|| {
                self.strips
                    .par_iter_mut()
                    .zip(layers)
                    .for_each(|(strip, layer)| strip.render(data, layer))
            });
        } else {
            self.strips[0].render(data, layers.pop().unwrap());
        }
        #[cfg(feature = "bench-window")]
        {
            self.raster_time = start.elapsed();
        }
        pixels.into_flattened()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::Point;

    fn sample(x: f64, values: [f64; CHANNELS]) -> Point {
        Point {
            x,
            wall_ms: x * 1000.,
            values,
            interval_ms: 100.,
            segment: 1.,
            magnitude: f64::NAN,
        }
    }

    fn blank_trace() -> Trace {
        Trace {
            min: 0.,
            max: 10.,
            width: 0.,
            color: [200, 150, 50, 255],
            fill: 0,
        }
    }

    #[test]
    fn gradient_fill_fades_top_down_and_attenuates_with_multiple_channels() {
        let mut data = Recording::default();
        for i in 0..20 {
            data.push(sample(i as f64, [8., 8., 8., 8., 0., 0., 0., 0.]));
        }
        let mut single = [blank_trace(); CHANNELS];
        single[0] = Trace {
            min: 0.,
            max: 10.,
            width: 1.,
            color: [50, 180, 240, 255],
            fill: 38,
        };
        let mut multi = single;
        for slot in &mut multi[..4] {
            *slot = single[0];
        }
        let mut painter = Painter::default();
        let make_plot = |traces| Plot {
            width: 64,
            height: 200,
            start: 0.,
            end: 19.,
            traces,
        };
        let single_px = painter.render(&data, &make_plot(single));
        let multi_px = painter.render(&data, &make_plot(multi));
        let alpha_at = |buf: &[u8], y: usize| buf[(y * 64 + 32) * 4 + 3];

        // Curve is at y = 40 (8/10 of height 200). Just below stroke should have
        // gentle gradient alpha fading smoothly to zero before bottom region.
        let near_single = alpha_at(&single_px, 46);
        let mid_single = alpha_at(&single_px, 68);
        let bottom_single = alpha_at(&single_px, 160);
        assert!(near_single > mid_single && mid_single > bottom_single);
        assert_eq!(bottom_single, 0);

        // Multi-channel fill stays clean at the bottom and never piles up into heavy mud.
        let near_multi = alpha_at(&multi_px, 46);
        let bottom_multi = alpha_at(&multi_px, 160);
        assert_eq!(bottom_multi, 0);
        assert!(near_multi < 75);
    }

    #[test]
    fn signed_trace_fades_toward_zero_and_skips_missing_gaps() {
        let mut data = Recording::default();
        for i in 0..20 {
            let v = if (8..=11).contains(&i) { f64::NAN } else { -4. };
            data.push(sample(i as f64, [v, 0., 0., 0., 0., 0., 0., 0.]));
        }
        let mut traces = [blank_trace(); CHANNELS];
        traces[0] = Trace {
            min: -5.,
            max: 5.,
            width: 1.,
            color: [220, 120, 60, 255],
            fill: 60,
        };
        let mut painter = Painter::default();
        let pixels = painter.render(
            &data,
            &Plot {
                width: 60,
                height: 200,
                start: 0.,
                end: 19.,
                traces,
            },
        );
        let alpha_at = |x: usize, y: usize| pixels[(y * 60 + x) * 4 + 3];
        // Zero line is at y = 100, trace is at y = 180. Fade climbs upward from y = 180.
        assert!(alpha_at(10, 174) > alpha_at(10, 150));
        assert_eq!(alpha_at(10, 50), 0);
        // Middle gap column stays completely transparent.
        assert_eq!(alpha_at(30, 174), 0);
    }
}
