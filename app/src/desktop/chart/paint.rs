// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::recording::plot::{Color, Painter, Pending, Plot, Trace};
use crate::recording::Stats;
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Default)]
struct Texture {
    painter: Painter,
    cached: Option<(Plot, usize, Arc<RenderImage>)>,
}

#[derive(PartialEq)]
struct TextEpoch {
    scale_bits: u32,
    mono_font: Font,
    ui_font: Font,
    text_size: u32,
    hud_size: u32,
    ui_size: u32,
}

struct StyleBucket {
    kind: u8,
    color: [u32; 4],
    current: HashMap<String, ShapedLine>,
    previous: HashMap<String, ShapedLine>,
}

// Per-chart shaped text cache keyed by (DPI, fonts, sizes, style, color, text).
// Two-generation buckets keep hot axis/unit/marker labels warm with bounded
// memory and zero DirectWrite/CoreText shaping or String allocations on hits.
#[derive(Default)]
struct TextCache {
    epoch: Option<TextEpoch>,
    buckets: Vec<StyleBucket>,
}

const STYLE_TEXT: u8 = 0;
const STYLE_TEXT_BOLD: u8 = 1;
const STYLE_HUD: u8 = 2;
const STYLE_UI: u8 = 3;
const BUCKET_LIMIT: usize = 128;

#[inline]
fn color_key(color: Hsla) -> [u32; 4] {
    [
        color.h.to_bits(),
        color.s.to_bits(),
        color.l.to_bits(),
        color.a.to_bits(),
    ]
}

impl TextCache {
    fn sync(&mut self, scale: f32, text: &Text, hud: &Text, ui: &Text) {
        let next = TextEpoch {
            scale_bits: scale.to_bits(),
            mono_font: text.font.clone(),
            ui_font: ui.font.clone(),
            text_size: f32::from(text.size).to_bits(),
            hud_size: f32::from(hud.size).to_bits(),
            ui_size: f32::from(ui.size).to_bits(),
        };
        if self.epoch.as_ref() != Some(&next) {
            self.buckets.clear();
            self.epoch = Some(next);
        }
    }

    fn clear(&mut self) {
        self.epoch = None;
        self.buckets.clear();
    }

    fn shape(
        &mut self,
        kind: u8,
        style: &Text,
        value: &str,
        color: Hsla,
        window: &Window,
    ) -> &ShapedLine {
        let key = color_key(color);
        let idx = match self
            .buckets
            .iter()
            .position(|b| b.kind == kind && b.color == key)
        {
            Some(idx) => idx,
            None => {
                self.buckets.push(StyleBucket {
                    kind,
                    color: key,
                    current: HashMap::new(),
                    previous: HashMap::new(),
                });
                self.buckets.len() - 1
            }
        };
        let bucket = &mut self.buckets[idx];
        if !bucket.current.contains_key(value) {
            let shaped = bucket
                .previous
                .remove(value)
                .unwrap_or_else(|| style.line(value.to_owned(), color, window));
            if bucket.current.len() >= BUCKET_LIMIT {
                std::mem::swap(&mut bucket.previous, &mut bucket.current);
                bucket.current.clear();
            }
            bucket.current.insert(value.to_owned(), shaped);
        }
        &bucket.current[value]
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        kind: u8,
        style: &Text,
        value: &str,
        anchor: Point<Pixels>,
        align: f32,
        color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line = self.shape(kind, style, value, color, window);
        let height = style.size * 1.35;
        let position = point(anchor.x - line.width * align, anchor.y - height * 0.5);
        let _ = line.paint(position, height, TextAlign::Left, None, window, cx);
    }
}

#[derive(Default)]
pub(super) struct Buffer {
    main: Texture,
    navigation: Texture,
    text: TextCache,
    scratch: String,
}

impl Buffer {
    pub(super) fn release(&mut self, cx: &mut App) {
        for texture in [&mut self.main, &mut self.navigation] {
            if let Some((_, _, image)) = texture.cached.take() {
                cx.drop_image(image, None);
            }
        }
        self.text.clear();
        self.scratch.clear();
    }
}

impl Texture {
    fn matches(&self, plot: &Plot, end_index: usize) -> bool {
        self.cached
            .as_ref()
            .is_some_and(|(old, n, _)| old == plot && *n == end_index)
    }

    fn draw(
        &mut self,
        plot: Plot,
        data: &Recording,
        bounds: Rect,
        window: &mut Window,
        pending: Option<Pending>,
    ) {
        if data.is_empty() {
            return;
        }
        #[cfg(feature = "bench-window")]
        let mut raster = Duration::ZERO;
        let end_index = (data.window(plot.start, plot.end).end + 1).min(data.len());
        if !self.matches(&plot, end_index) {
            let pixels = pending
                .and_then(|job| job.finish(&plot, &mut self.painter))
                .unwrap_or_else(|| self.painter.render(data, &plot));
            #[cfg(feature = "bench-window")]
            {
                raster = self.painter.raster_time;
            }
            let Some(raw) =
                image::RgbaImage::from_raw(plot.width as u32, plot.height as u32, pixels)
            else {
                return;
            };
            let image = Arc::new(RenderImage::new([image::Frame::new(raw)]));
            if let Some((_, _, previous)) = self.cached.replace((plot, end_index, image)) {
                let _ = window.drop_image(previous);
            }
        }
        #[cfg(feature = "bench-window")]
        let ready = Instant::now();
        if let Some((_, _, image)) = &self.cached {
            let _ = window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false);
        }
        #[cfg(feature = "bench-window")]
        bench_window::finish_texture(raster, ready);
    }
}

const STEPS: usize = 5;

const TIME_STEPS: &[f64] = &[
    1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 900., 1800., 3600., 7200., 14400., 21600.,
    43200., 86400.,
];

fn nice_step(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0. {
        return 1.;
    }
    let order = 10f64.powf(raw.log10().floor());
    let norm = raw / order;
    let mult = if norm <= 1.0 + 1e-9 {
        1.
    } else if norm <= 2.0 + 1e-9 {
        2.
    } else if norm <= 2.5 + 1e-9 {
        2.5
    } else if norm <= 5.0 + 1e-9 {
        5.
    } else {
        10.
    };
    mult * order
}

fn nice_time_step(span: f64, target: usize) -> f64 {
    if !span.is_finite() || span <= 0. {
        return 1.;
    }
    let raw = span / target.max(1) as f64;
    if raw < 1. {
        return nice_step(raw).max(0.001);
    }
    for &step in TIME_STEPS {
        if step >= raw - 1e-9 {
            return step;
        }
    }
    nice_step(raw / 3600.) * 3600.
}

fn axis(stats: Stats, headroom: f64, offset: f64, fallback: f64) -> Axis {
    if stats.count == 0 {
        return (0., fallback);
    }
    let below = -stats.min.min(0.);
    let above = stats.max.max(0.);
    let span = below + above;
    if span < 1e-12 {
        return (0., fallback);
    }
    let negatives = if below == 0. {
        0.
    } else if above == 0. {
        STEPS as f64
    } else {
        (below / span * STEPS as f64)
            .round()
            .clamp(1., (STEPS - 1) as f64)
    };
    let estimate = (below / negatives.max(1.)).max(above / (STEPS as f64 - negatives).max(1.))
        * (1. + headroom);
    let step = nice_step(estimate);
    let min = -(negatives + offset * STEPS as f64) * step;
    (min, min + STEPS as f64 * step)
}

fn bgra(color: Hsla) -> Color {
    let rgb = color.to_rgb();
    [
        (rgb.b * 255.).round() as u8,
        (rgb.g * 255.).round() as u8,
        (rgb.r * 255.).round() as u8,
        255,
    ]
}

fn write_number(buf: &mut String, value: f64, precision: usize) {
    buf.clear();
    if value.abs() < 1e-12 {
        buf.push('0');
        return;
    }
    if value.abs() >= 10000. || value.abs() < 0.001 {
        let _ = write!(buf, "{value:.1e}");
        return;
    }
    let _ = write!(buf, "{value:.precision$}");
    if buf.contains('.') {
        let len = buf.trim_end_matches('0').trim_end_matches('.').len();
        buf.truncate(len);
    }
}

fn write_elapsed_tick(buf: &mut String, t: f64, step: f64, span_end: f64) {
    buf.clear();
    let t = if t.abs() < 1e-9 { 0. } else { t };
    if step < 1. {
        let digits = if step < 0.01 {
            3
        } else if step < 0.1 {
            2
        } else {
            1
        };
        if span_end < 60. {
            let _ = write!(buf, "{t:.digits$}s");
            return;
        }
        let total = t.max(0.);
        let mins = (total / 60.).floor() as u64;
        let secs = total - mins as f64 * 60.;
        let width = digits + 3;
        let _ = write!(buf, "{mins:02}:{secs:0width$.digits$}");
        return;
    }
    let total = t.max(0.).round() as u64;
    let h = total / 3600;
    let m = (total / 60) % 60;
    let s = total % 60;
    if span_end >= 3600. || h > 0 {
        let _ = write!(buf, "{h:02}:{m:02}:{s:02}");
    } else {
        let _ = write!(buf, "{m:02}:{s:02}");
    }
}

fn write_wall_tick(buf: &mut String, wall_ms: i64, step: f64) -> bool {
    let Some(dt) = chrono::DateTime::from_timestamp_millis(wall_ms) else {
        return false;
    };
    let dt = dt.with_timezone(&chrono::Local);
    let fmt = if step < 0.01 {
        "%H:%M:%S%.3f"
    } else if step < 0.1 {
        "%H:%M:%S%.2f"
    } else if step < 1. {
        "%H:%M:%S%.1f"
    } else {
        "%H:%M:%S"
    };
    buf.clear();
    let _ = write!(buf, "{}", dt.format(fmt));
    true
}

struct Text {
    font: Font,
    size: Pixels,
}

impl Text {
    fn line(&self, value: impl Into<SharedString>, color: Hsla, window: &Window) -> ShapedLine {
        let value = value.into();
        let run = TextRun {
            font: self.font.clone(),
            color,
            len: value.len(),
            underline: None,
            strikethrough: None,
            background_color: None,
        };
        window
            .text_system()
            .shape_line(value, self.size, &[run], None)
    }
}

struct SideLayout {
    gutter: Pixels,
    offsets: [Option<Pixels>; 2],
}

pub(super) struct Frame {
    s: Skin,
    overview: bool,
    range: Axis,
    domain: Axis,
    auto_width: bool,
    traces: [Trace; 8],
    cursor: Option<usize>,
    active_handles: [bool; 2],
    wall: bool,
    labels: Option<[String; 8]>,
    text: Text,
    text_bold: Text,
    hud_text: Text,
    ui: Text,
    pending: Option<Pending>,
}

impl Frame {
    pub fn new(view: &Desktop, overview: bool) -> Self {
        let mut s = view.skin;
        // Keep space for the four axes when a small window is heavily zoomed.
        if !overview {
            s.scale *= (view.size.width / 730.)
                .min(view.size.height / 450.)
                .clamp(0.65, 1.);
        }
        let prefs = &view.prefs;
        let range = view.chart.range(&view.data);
        let mut visible = prefs.channels();
        let mut stats = view.chart.frozen.unwrap_or(view.data.summary).signals;
        let power = if stats[2].count > 0 { 2 } else { 0 };
        if overview {
            visible = [false; 8];
            visible[power] = true;
        }
        for ch in 4..8 {
            if visible[ch] && stats[ch].count > 0 {
                stats[0].count += stats[ch].count;
                stats[0].min = stats[0].min.min(stats[ch].min);
                stats[0].max = stats[0].max.max(stats[ch].max);
            }
        }
        let headroom = if prefs.text("chartHeadroomMode") == "custom" {
            prefs.number("chartHeadroomPercent").clamp(0., 100.) / 100.
        } else {
            0.25
        };
        let opacity = [
            "opacityVoltage",
            "opacityCurrent",
            "opacityPower",
            "opacityTemp",
        ];
        let axes: [Axis; 4] = std::array::from_fn(|i| {
            let offset = prefs.values["chartCurveNudge"][SIGNALS[i]]
                .as_f64()
                .unwrap_or_default()
                .clamp(-35., 35.)
                / 100.;
            axis(
                stats[i],
                headroom,
                if overview { 0. } else { offset },
                [25., 5., 100., 50.][i],
            )
        });
        let traces = std::array::from_fn(|i| {
            let (min, max) = axes[if i < 4 { i } else { 0 }];
            let width = prefs.values["chartLineWidths"][SIGNALS[i]]
                .as_f64()
                .unwrap_or(1.25)
                .clamp(0.5, 6.);
            let fill = if !visible[i] || i >= 4 {
                0
            } else if overview {
                35
            } else if prefs.flag("chartFillEnabled") {
                (prefs.number(opacity[i]).clamp(0., 100.) * 2.55).round() as u8
            } else {
                0
            };
            let width = if !visible[i] {
                0.
            } else if overview {
                1.25
            } else {
                width as f32
            };
            Trace {
                min,
                max,
                width,
                fill,
                color: bgra(s.colors[i]),
            }
        });
        let mono_font = view.mono_font();
        let mono_bold = Font {
            weight: FontWeight::SEMIBOLD,
            ..mono_font.clone()
        };
        Self {
            s,
            overview,
            range,
            traces,
            cursor: view.chart.cursor,
            active_handles: view.chart.active_handles(),
            wall: prefs.flag("useSystemTime"),
            domain: view.chart.overview_range(&view.data),
            auto_width: !overview && prefs.flag("chartAutoLineWidth"),
            labels: (!overview && view.chart.cursor.is_some())
                .then(|| LABELS.map(|name| view.t(name))),
            text: Text {
                font: mono_font.clone(),
                size: s.p(10.5),
            },
            text_bold: Text {
                font: mono_bold,
                size: s.p(10.5),
            },
            hud_text: Text {
                font: mono_font,
                size: s.p(11.5),
            },
            pending: None,
            ui: Text {
                font: font(view.ui_font()),
                size: s.p(11.),
            },
        }
    }

    fn axis_active(&self, i: usize) -> bool {
        self.traces[i].width > 0. || (i == 0 && self.traces[4..].iter().any(|t| t.width > 0.))
    }

    fn axis_max_chars(&self, i: usize, scratch: &mut String) -> usize {
        let trace = &self.traces[i];
        let mut longest = UNITS[i].chars().count();
        for row in 0..=STEPS {
            let value = trace.min + (trace.max - trace.min) * row as f64 / STEPS as f64;
            write_number(scratch, value, 3);
            longest = longest.max(scratch.chars().count());
        }
        longest
    }

    fn side_layout(
        &self,
        channels: [usize; 2],
        max_width: Pixels,
        scratch: &mut String,
    ) -> SideLayout {
        let s = self.s;
        let active = [self.axis_active(channels[0]), self.axis_active(channels[1])];
        let char_w = 6.35;
        let mut offsets = [None, None];
        let gutter = match active {
            [false, false] => s.p(12.),
            [true, false] => {
                offsets[0] = Some(s.p(7.));
                let w0 = (self.axis_max_chars(channels[0], scratch) as f32 * char_w).max(18.);
                s.p((7. + w0 + 10.).clamp(38., 60.))
            }
            [false, true] => {
                offsets[1] = Some(s.p(7.));
                let w1 = (self.axis_max_chars(channels[1], scratch) as f32 * char_w).max(18.);
                s.p((7. + w1 + 10.).clamp(38., 60.))
            }
            [true, true] => {
                let w0 = (self.axis_max_chars(channels[0], scratch) as f32 * char_w).max(18.);
                let w1 = (self.axis_max_chars(channels[1], scratch) as f32 * char_w).max(18.);
                let second = 7. + w0 + 8.;
                offsets[0] = Some(s.p(7.));
                offsets[1] = Some(s.p(second));
                s.p((second + w1 + 10.).clamp(58., 78.))
            }
        };
        SideLayout {
            gutter: gutter.min(max_width),
            offsets,
        }
    }

    // The last plot bounds are usually exact during a gesture. Start drawing
    // the traces while GPUI lays out the controls. The job lives for this one
    // frame and paint checks the final plot, including scale and dimensions.
    pub fn prepare(&mut self, view: &Desktop, data: &Arc<Recording>, scale: f32) {
        let area = view.chart.plot.get();
        if data.is_empty() || area.size.width <= px(0.) || area.size.height <= px(0.) {
            return;
        }
        let plot = self.spec(data, area, scale);
        let end_index = (data.window(plot.start, plot.end).end + 1).min(data.len());
        let texture = &mut view.chart.buffer.borrow_mut().main;
        if !texture.matches(&plot, end_index) {
            self.pending = texture.painter.prepare(data.clone(), plot);
        }
    }

    fn spec(&self, data: &Recording, area: Rect, scale: f32) -> Plot {
        let s = self.s;
        let (start, end) = if self.overview {
            self.domain
        } else {
            self.range
        };
        let factor = if self.auto_width {
            let density =
                data.window(start, end).len() as f32 * s.scale / f32::from(area.size.width);
            density.max(1.).powf(-0.22).max(0.5)
        } else {
            1.
        };
        Plot {
            width: ((f32::from(area.size.width) * scale).round() as usize).clamp(1, 8192),
            height: ((f32::from(area.size.height) * scale).round() as usize).clamp(1, 4096),
            start,
            end,
            traces: self.traces.map(|mut t| {
                t.width *= s.scale * scale * factor;
                t
            }),
        }
    }

    pub fn paint(
        mut self,
        data: &Recording,
        bounds: Rect,
        buffer: &mut Buffer,
        window: &mut Window,
        cx: &mut App,
    ) -> Rect {
        let s = self.s;
        let (left_side, right_side, area) = if self.overview {
            (
                SideLayout {
                    gutter: px(0.),
                    offsets: [None, None],
                },
                SideLayout {
                    gutter: px(0.),
                    offsets: [None, None],
                },
                bounds,
            )
        } else {
            let max_side = bounds.size.width * 0.22;
            let left_side = self.side_layout([0, 1], max_side, &mut buffer.scratch);
            let right_side = self.side_layout([2, 3], max_side, &mut buffer.scratch);
            let top = s.p(25.);
            let bottom = s.p(25.);
            let area = Bounds::new(
                point(bounds.left() + left_side.gutter, bounds.top() + top),
                size(
                    (bounds.size.width - left_side.gutter - right_side.gutter).max(px(1.)),
                    (bounds.size.height - top - bottom).max(px(1.)),
                ),
            );
            (left_side, right_side, area)
        };
        if area.size.width <= px(0.) || area.size.height <= px(0.) {
            return area;
        }
        let scale = window.scale_factor();
        let line = px(1. / scale);
        if self.overview {
            window.paint_quad(
                fill(area, s.plot_bg)
                    .corner_radii(s.p(4.))
                    .border_widths(px(1.))
                    .border_color(s.line),
            );
        } else {
            buffer
                .text
                .sync(scale, &self.text, &self.hud_text, &self.ui);
            // Dedicated recessed oscilloscope viewport surface.
            window.paint_quad(fill(area, s.plot_bg));
            self.axes(
                bounds,
                area,
                &left_side,
                &right_side,
                data,
                &mut buffer.text,
                &mut buffer.scratch,
                window,
                cx,
            );
        }
        let plot = self.spec(data, area, scale);
        if self.overview {
            buffer.navigation.draw(plot, data, area, window, None);
            if data.len() > 1 {
                self.handles(area, plot.start, plot.end, window);
            }
        } else {
            buffer
                .main
                .draw(plot, data, area, window, self.pending.take());
            let (text_cache, scratch) = (&mut buffer.text, &mut buffer.scratch);
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                self.markers(area, data, text_cache, scratch, window, cx);
                if let Some(index) = self.cursor.filter(|i| *i < data.len()) {
                    self.crosshair(area, data, index, text_cache, scratch, window, cx);
                }
            });
            // Crisp physical 1px viewport frame around the oscilloscope screen.
            for edge in [
                Bounds::new(area.origin, size(area.size.width, line)),
                Bounds::new(
                    point(area.left(), area.bottom() - line),
                    size(area.size.width, line),
                ),
                Bounds::new(area.origin, size(line, area.size.height)),
                Bounds::new(
                    point(area.right() - line, area.top()),
                    size(line, area.size.height),
                ),
            ] {
                window.paint_quad(fill(edge, s.line));
            }
        }
        area
    }

    #[allow(clippy::too_many_arguments)]
    fn axes(
        &self,
        bounds: Rect,
        area: Rect,
        left_side: &SideLayout,
        right_side: &SideLayout,
        data: &Recording,
        text_cache: &mut TextCache,
        scratch: &mut String,
        w: &mut Window,
        cx: &mut App,
    ) {
        let s = self.s;
        let width = area.size.width;
        let height = area.size.height;
        let (left, right) = self.range;
        let span = (right - left).max(1e-9);
        let line = px(1. / w.scale_factor());
        let tick_len = s.p(3.);

        // Human-friendly X-axis "Nice Time Ticks" with subtle physical 1px gridlines.
        let target_x = (f32::from(width) / f32::from(s.p(if self.wall { 96. } else { 80. })))
            .clamp(2., 12.) as usize;
        let step_x = nice_time_step(span, target_x);
        let wall_base_s = if self.wall {
            data.nearest(left).and_then(|idx| {
                let p = data.at(idx);
                (p.wall_ms.is_finite() && p.wall_ms > 0.).then_some(p.wall_ms / 1000. - p.x)
            })
        } else {
            None
        };
        let first_tick = if let Some(base) = wall_base_s {
            let wall_left = left + base;
            let snapped = ((wall_left / step_x) - 1e-9).ceil() * step_x;
            snapped - base
        } else {
            ((left / step_x) - 1e-9).ceil() * step_x
        };
        let mut last_label_right = bounds.left() - s.p(100.);
        let mut k = 0usize;
        while k < 64 {
            let t = first_tick + k as f64 * step_x;
            if t > right + step_x * 1e-6 {
                break;
            }
            k += 1;
            let ratio = ((t - left) / span).clamp(0., 1.) as f32;
            let x = area.left() + width * ratio;
            if x > area.left() + line && x < area.right() - line {
                w.paint_quad(fill(
                    Bounds::new(point(x, area.top()), size(line, height)),
                    s.grid,
                ));
            }
            // Crisp 3px outward tick mark on bottom axis edge.
            w.paint_quad(fill(
                Bounds::new(point(x, area.bottom()), size(line, tick_len)),
                s.line_strong,
            ));
            if data.is_empty() {
                continue;
            }
            if let Some(base) = wall_base_s {
                let wall_ms = ((t + base) * 1000.).round() as i64;
                if !write_wall_tick(scratch, wall_ms, step_x) {
                    write_elapsed_tick(scratch, t, step_x, right);
                }
            } else {
                write_elapsed_tick(scratch, t, step_x, right);
            }
            let shaped = text_cache.shape(STYLE_TEXT, &self.text, scratch, s.muted, w);
            let label_left = (x - shaped.width * 0.5).clamp(
                bounds.left() + s.p(2.),
                bounds.right() - shaped.width - s.p(2.),
            );
            if label_left >= last_label_right + s.p(8.) {
                let label_height = self.text.size * 1.35;
                let y = area.bottom() + s.p(14.) - label_height * 0.5;
                let _ = shaped.paint(
                    point(label_left, y),
                    label_height,
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
                last_label_right = label_left + shaped.width;
            }
        }

        // Horizontal nice-step gridlines & active Y-axes.
        let has_left = left_side.offsets.iter().any(Option::is_some);
        let has_right = right_side.offsets.iter().any(Option::is_some);
        for row in 0..=STEPS {
            let y = area.bottom() - height * (row as f32 / STEPS as f32);
            if row > 0 && row < STEPS {
                w.paint_quad(fill(
                    Bounds::new(point(area.left(), y), size(width, line)),
                    s.grid,
                ));
            }
            if height < s.p(108.) && row % 2 != 0 && row != STEPS {
                continue;
            }
            // Crisp 3px outward tick marks on active left/right Y-axes.
            if has_left {
                w.paint_quad(fill(
                    Bounds::new(point(area.left() - tick_len, y), size(tick_len, line)),
                    s.line_strong,
                ));
            }
            if has_right {
                w.paint_quad(fill(
                    Bounds::new(point(area.right(), y), size(tick_len, line)),
                    s.line_strong,
                ));
            }
            for i in 0..4 {
                let Some((x, align)) = (match i {
                    0 => left_side.offsets[0].map(|off| (area.left() - off, 1.)),
                    1 => left_side.offsets[1].map(|off| (area.left() - off, 1.)),
                    2 => right_side.offsets[0].map(|off| (area.right() + off, 0.)),
                    _ => right_side.offsets[1].map(|off| (area.right() + off, 0.)),
                }) else {
                    continue;
                };
                let trace = &self.traces[i];
                let value = trace.min + (trace.max - trace.min) * row as f64 / STEPS as f64;
                if row == 0 {
                    text_cache.draw(
                        STYLE_TEXT_BOLD,
                        &self.text_bold,
                        UNITS[i],
                        point(x, area.top() - s.p(15.)),
                        align,
                        s.colors[i],
                        w,
                        cx,
                    );
                }
                write_number(scratch, value, 3);
                text_cache.draw(
                    STYLE_TEXT,
                    &self.text,
                    scratch,
                    point(x, y),
                    align,
                    s.colors[i],
                    w,
                    cx,
                );
            }
        }
    }

    fn handles(&self, area: Rect, start: f64, end: f64, w: &mut Window) {
        let s = self.s;
        let line = px(1. / w.scale_factor());
        let project = |x| area.left() + area.size.width * ((x - start) / (end - start)) as f32;
        let a = project(self.range.0);
        let b = project(self.range.1);
        let dim = s.bg.opacity(if s.dark { 0.72 } else { 0.66 });
        if a > area.left() {
            w.paint_quad(fill(
                Bounds::new(area.origin, size(a - area.left(), area.size.height)),
                dim,
            ));
        }
        if b < area.right() {
            w.paint_quad(fill(
                Bounds::new(
                    point(b, area.top()),
                    size(area.right() - b, area.size.height),
                ),
                dim,
            ));
        }
        let any_active = self.active_handles[0] || self.active_handles[1];
        let selected = Bounds::new(
            point(a, area.top()),
            size((b - a).max(px(1.)), area.size.height),
        );
        let wash = if any_active {
            s.hot.opacity(if s.dark { 0.10 } else { 0.07 })
        } else if s.dark {
            hsla(0., 0., 1., 0.04)
        } else {
            hsla(0., 0., 0., 0.035)
        };
        w.paint_quad(fill(selected, wash));
        // Quiet 1px top & bottom selection rails (neutral at rest, subtle accent when active).
        let edge_color = if any_active {
            s.hot.opacity(if s.dark { 0.55 } else { 0.45 })
        } else {
            s.line_strong
        };
        w.paint_quad(fill(
            Bounds::new(point(a, area.top()), size((b - a).max(px(1.)), line)),
            edge_color,
        ));
        w.paint_quad(fill(
            Bounds::new(
                point(a, area.bottom() - line),
                size((b - a).max(px(1.)), line),
            ),
            edge_color,
        ));
        // Calm neutral precision grips at rest, highlighting to `s.hot` only on hover/drag.
        let grip_w = s.p(5.);
        for (idx, x) in [a, b].into_iter().enumerate() {
            let active = self.active_handles[idx];
            let left = (x - grip_w * 0.5)
                .max(area.left())
                .min(area.right() - grip_w);
            let handle = Bounds::new(point(left, area.top()), size(grip_w, area.size.height));
            if active {
                w.paint_quad(fill(handle, s.hot).corner_radii(s.p(2.)));
                w.paint_quad(fill(
                    Bounds::new(
                        point(handle.center().x - line * 0.5, area.center().y - s.p(5.)),
                        size(line, s.p(10.)),
                    ),
                    s.on_accent.opacity(0.9),
                ));
            } else {
                w.paint_quad(
                    fill(handle, s.raised)
                        .corner_radii(s.p(2.))
                        .border_widths(px(1.))
                        .border_color(s.line_strong),
                );
                w.paint_quad(fill(
                    Bounds::new(
                        point(handle.center().x - line * 0.5, area.center().y - s.p(5.)),
                        size(line, s.p(10.)),
                    ),
                    s.muted.opacity(0.75),
                ));
            }
        }
    }

    fn markers(
        &self,
        area: Rect,
        data: &Recording,
        text_cache: &mut TextCache,
        scratch: &mut String,
        w: &mut Window,
        cx: &mut App,
    ) {
        if data.markers.is_empty() {
            return;
        }
        let s = self.s;
        let line_w = px(1. / w.scale_factor());
        let (left, right) = self.range;
        let mut next = [area.left(); 3];
        let mut last_line = area.left() - px(1.);
        for (&index, label) in data.markers.range(data.window(left, right)) {
            let x =
                area.left() + area.size.width * ((data.x(index) - left) / (right - left)) as f32;
            if x - last_line >= px(1.) {
                w.paint_quad(fill(
                    Bounds::new(point(x, area.top()), size(line_w, area.size.height)),
                    s.line_strong,
                ));
                last_line = x;
            }
            if next.iter().all(|start| x < *start) {
                continue;
            }
            scratch.clear();
            for ch in label.chars().take(24) {
                scratch.push(ch);
            }
            if scratch.len() < label.len() {
                scratch.push('…');
            }
            let dot_pad = s.p(12.);
            let mut line = text_cache.shape(STYLE_UI, &self.ui, scratch, s.ink, w);
            if line.width + dot_pad + s.p(12.) > area.size.width {
                if let Some(end) =
                    line.index_for_x((area.size.width - dot_pad - s.p(20.)).max(px(0.)))
                {
                    scratch.truncate(end);
                    scratch.push('…');
                    line = text_cache.shape(STYLE_UI, &self.ui, scratch, s.ink, w);
                }
            }
            let width = line.width + dot_pad + s.p(10.);
            let left = (x + s.p(3.)).min(area.right() - width).max(area.left());
            if let Some(lane) = next.iter().position(|&start| left >= start) {
                let top = area.top() + s.p(4. + lane as f32 * 22.);
                let tag = Bounds::new(point(left, top), size(width, s.p(19.)));
                let radius = Corners::all(s.p(4.));
                if !s.dark {
                    w.paint_drop_shadows(
                        tag,
                        radius,
                        &[BoxShadow {
                            color: hsla(0., 0., 0., 0.06),
                            offset: point(px(0.), s.p(1.)),
                            blur_radius: s.p(3.),
                            spread_radius: px(0.),
                            inset: false,
                        }],
                    );
                }
                w.paint_quad(
                    fill(tag, s.raised.opacity(0.94))
                        .corner_radii(radius)
                        .border_widths(px(1.))
                        .border_color(s.line),
                );
                // Quiet 4px precision dot + neutral label instead of loud blue capsule.
                w.paint_quad(
                    fill(
                        Bounds::new(
                            point(left + s.p(6.), top + s.p(7.5)),
                            size(s.p(4.), s.p(4.)),
                        ),
                        s.hot,
                    )
                    .corner_radii(s.p(2.)),
                );
                let _ = line.paint(
                    point(left + s.p(14.), top),
                    s.p(19.),
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
                next[lane] = left + width + s.p(4.);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn crosshair(
        &self,
        area: Rect,
        data: &Recording,
        index: usize,
        text_cache: &mut TextCache,
        scratch: &mut String,
        w: &mut Window,
        cx: &mut App,
    ) {
        let s = self.s;
        let line_w = px(1. / w.scale_factor());
        let p = data.at(index);
        let x = area.left()
            + area.size.width * ((p.x - self.range.0) / (self.range.1 - self.range.0)) as f32;
        w.paint_quad(fill(
            Bounds::new(point(x, area.top()), size(line_w, area.size.height)),
            s.line_strong,
        ));
        let visible = (0..8).filter(|&i| self.traces[i].width > 0. && p.values[i].is_finite());
        let count = visible.clone().count();
        let compact = area.size.height < s.p(58. + count as f32 * 19.);
        let width = s.p(if compact { 210. } else { 182. }).min(area.size.width);
        let height = if compact {
            s.p(28. + count.div_ceil(2) as f32 * 16.)
        } else {
            s.p(34. + count as f32 * 19.)
        };
        let left = if area.right() - x > width + s.p(20.) {
            x + s.p(10.)
        } else {
            (x - width - s.p(10.)).max(area.left() + s.p(4.))
        };
        let top = area.top() + s.p(if compact { 4. } else { 10. });
        for i in visible.clone() {
            let t = &self.traces[i];
            let y =
                area.bottom() - area.size.height * ((p.values[i] - t.min) / (t.max - t.min)) as f32;
            w.paint_quad(
                fill(
                    Bounds::new(point(x - s.p(3.5), y - s.p(3.5)), size(s.p(7.), s.p(7.))),
                    s.colors[i],
                )
                .corner_radii(s.p(3.5))
                .border_widths(s.p(1.5))
                .border_color(s.plot_bg),
            );
        }
        let box_rect = Bounds::new(point(left, top), size(width, height));
        let radius = Corners::all(s.p(6.));
        w.paint_drop_shadows(
            box_rect,
            radius,
            &[BoxShadow {
                color: hsla(0., 0., 0., if s.dark { 0.42 } else { 0.12 }),
                offset: point(px(0.), s.p(4.)),
                blur_radius: s.p(12.),
                spread_radius: px(0.),
                inset: false,
            }],
        );
        w.paint_quad(
            fill(box_rect, s.raised.opacity(0.97))
                .border_widths(px(1.))
                .border_color(s.line_strong)
                .corner_radii(radius),
        );
        let time_text = shell::time_label(data, p.x, self.wall);
        text_cache.draw(
            STYLE_HUD,
            &self.hud_text,
            &time_text,
            point(left + s.p(10.), top + s.p(if compact { 12. } else { 14. })),
            0.,
            s.ink,
            w,
            cx,
        );
        if !compact && count > 0 {
            w.paint_quad(fill(
                Bounds::new(
                    point(left + px(1.), top + s.p(25.)),
                    size((width - px(2.)).max(px(0.)), line_w),
                ),
                s.grid,
            ));
        }
        for (n, i) in visible.enumerate() {
            let digits = match i {
                3 => 1,
                4..=7 => 2,
                _ => 4,
            };
            scratch.clear();
            let _ = write!(scratch, "{:.digits$} {}", p.values[i], UNITS[i]);
            if compact {
                let col_x = left + width * ((n % 2 + 1) as f32 * 0.5) - s.p(8.);
                let dot_x = left + width * ((n % 2) as f32 * 0.5) + s.p(8.);
                let y = top + s.p(29. + (n / 2) as f32 * 16.);
                w.paint_quad(
                    fill(
                        Bounds::new(point(dot_x, y - s.p(3.)), size(s.p(6.), s.p(6.))),
                        s.colors[i],
                    )
                    .corner_radii(s.p(3.)),
                );
                text_cache.draw(
                    STYLE_HUD,
                    &self.hud_text,
                    scratch,
                    point(col_x, y),
                    1.,
                    s.ink,
                    w,
                    cx,
                );
                continue;
            }
            let y = top + s.p(37. + n as f32 * 19.);
            w.paint_quad(
                fill(
                    Bounds::new(point(left + s.p(10.), y - s.p(3.)), size(s.p(6.), s.p(6.))),
                    s.colors[i],
                )
                .corner_radii(s.p(3.)),
            );
            if let Some(labels) = &self.labels {
                text_cache.draw(
                    STYLE_UI,
                    &self.ui,
                    &labels[i],
                    point(left + s.p(21.), y),
                    0.,
                    s.muted,
                    w,
                    cx,
                );
            }
            text_cache.draw(
                STYLE_HUD,
                &self.hud_text,
                scratch,
                point(left + width - s.p(10.), y),
                1.,
                s.ink,
                w,
                cx,
            );
        }
    }
}
