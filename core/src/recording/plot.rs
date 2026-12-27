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
    crossings: Vec<u8>,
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
    if base[3] == 0 || alpha == u8::MAX {
        return [color[0], color[1], color[2], alpha];
    }
    let below = (255 - u32::from(alpha)) * u32::from(base[3]);
    let above = u32::from(alpha) * 255;
    let total = below + above;
    let component =
        |i: usize| ((u32::from(base[i]) * below + u32::from(color[i]) * above) / total) as u8;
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
            output[0][x] = over(output[0][x], color, alpha);
            return;
        }
        let alpha = (opacity * (1. - top.fract())) as u8;
        output[0][x] = over(output[0][x], color, alpha);
        let last = output.len() - 1;
        if band.opacity >= 1. {
            for row in &mut output[1..last] {
                row[x] = color;
            }
        } else {
            // Adjacent pixels along a steep stroke often cover the same shade.
            // Reuse the exact blend until the underlying BGRA value changes.
            let alpha = opacity as u8;
            let mut previous = [0; 4];
            let mut blended = over(previous, color, alpha);
            for row in &mut output[1..last] {
                if row[x] != previous {
                    previous = row[x];
                    blended = over(previous, color, alpha);
                }
                row[x] = blended;
            }
        }
        let alpha = (opacity * (bottom - (end - 1) as f32)) as u8;
        output[last][x] = over(output[last][x], color, alpha);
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
            let dx = x - x0;
            let dy = y - y0;
            let slope = dy / dx.max(0.0001);
            let half = radius * (1. + slope * slope).sqrt();
            let ymin = y.min(y0) - radius;
            let ymax = y.max(y0) + radius;
            let begin = ((x0 - radius) as usize)
                .saturating_sub(self.left)
                .min(width);
            let stop = ((x + radius).ceil() as usize)
                .saturating_sub(self.left)
                .min(width);
            for (offset, slot) in spans[begin..stop].iter_mut().enumerate() {
                let column = begin + offset;
                let center = (column + self.left) as f32 + 0.5;
                let distance = (x0 - center).max(center - x).max(0.);
                let opacity = (0.5 + radius - distance).clamp(0., 1.);
                if opacity == 0. {
                    continue;
                }
                let line_y = y0 + (center - x0).clamp(0., dx.max(0.)) * slope;
                let (top, bottom) = if dx < 0.001 {
                    (ymin, ymax)
                } else {
                    ((line_y - half).max(ymin), (line_y + half).min(ymax))
                };
                // Coalesce coincident segments inside a physical pixel. Missing
                // samples already split the polyline in the projection.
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
        for (column, slot) in spans.iter_mut().enumerate() {
            if slot.opacity > 0. {
                self.span(column, *slot, trace.color);
                *slot = Span::default();
            }
        }
    }

    fn fill(&mut self, projection: &Projection, crossings: &mut Vec<u8>) {
        let width = self.width;
        let height = self.plot.height;
        crossings.clear();
        crossings.resize(width * (height + 1), 0);
        let mut baseline = [0; 4];
        let scale_x = self.plot.width as f64 / (self.plot.end - self.plot.start);
        for (i, trace) in self.plot.traces[..4].iter().enumerate() {
            let bit = 1 << i;
            if trace.fill == 0 {
                continue;
            }
            let scale_y = height as f64 / (trace.max - trace.min);
            let zero = ((trace.max * scale_y).round() as usize).min(height);
            baseline[i] = zero;
            for pair in projection.lines[i].windows(2) {
                let [a, b] = [pair[0], pair[1]];
                if !b.connect {
                    continue;
                }
                let x0 = (a.x - self.plot.start) * scale_x;
                let x1 = (b.x - self.plot.start) * scale_x;
                let begin = (x0.round() as usize).saturating_sub(self.left).min(width);
                let end = (x1.round() as usize).saturating_sub(self.left).min(width);
                if begin == end {
                    continue;
                }
                let slope = (b.y - a.y) / (x1 - x0);
                for x in begin..end {
                    let value = a.y + ((x + self.left) as f64 + 0.5 - x0) * slope;
                    let y = (((trace.max - value) * scale_y).round() as usize).min(height);
                    crossings[y * width + x] ^= bit as u8;
                    crossings[zero * width + x] ^= bit as u8;
                }
            }
        }
        // A single vertical prefix XOR composites all four shaded areas. No
        // per-sample polygons or repeated alpha blending over the whole canvas.
        // The extra row holds the current mask. A crossing on the bottom
        // boundary is outside the canvas. Most runs share a single colour.
        let (rows, active) = crossings.split_at_mut(width * height);
        active.fill(0);
        // Fade each fill towards its own zero line, including signed traces.
        // Rebuild the 16 composite colours only when an 8-bit alpha changes.
        // A fully opaque fill stays solid. Strokes are drawn after the shading.
        let mut palette = [[0; 4]; 16];
        let mut previous = [0; 4];
        let fade_scale = 1.5 / height as f32;
        for (y, (output, row)) in self
            .rows
            .iter_mut()
            .zip(rows.chunks_exact(width))
            .enumerate()
        {
            let opacity = std::array::from_fn(|i| {
                let fill = f32::from(self.plot.traces[i].fill);
                let fade = (baseline[i].abs_diff(y) as f32 * fade_scale).min(1.);
                (fill * (fade + (1. - fade) * fill / 255.)).round() as u8
            });
            if opacity != previous {
                for (i, alpha) in opacity.into_iter().enumerate() {
                    let bit = 1 << i;
                    for mask in 0..bit {
                        palette[mask | bit] = over(palette[mask], self.plot.traces[i].color, alpha);
                    }
                }
                previous = opacity;
            }
            let groups = width / 8 * 8;
            let blocks = output
                .as_chunks_mut::<8>()
                .0
                .iter_mut()
                .zip(row.as_chunks::<8>().0)
                .zip(active.as_chunks_mut::<8>().0);
            for ((pixels, changes), state) in blocks {
                let bits = u64::from_ne_bytes(*state) ^ u64::from_ne_bytes(*changes);
                state.copy_from_slice(&bits.to_ne_bytes());
                if bits == 0 {
                    continue;
                }
                if bits.rotate_left(8) == bits {
                    pixels.fill(palette[bits as u8 as usize]);
                } else {
                    for (pixel, mask) in pixels.iter_mut().zip(bits.to_ne_bytes()) {
                        *pixel = palette[mask as usize];
                    }
                }
            }
            for i in groups..width {
                active[i] ^= row[i];
                output[i] = palette[active[i] as usize];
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
            layer.fill(&self.projection, &mut self.crossings);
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
        let stride = plot.width.div_ceil(workers);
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
