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
    last_render: Option<Instant>,
    last_scale: f32,
}

#[derive(PartialEq)]
struct TextEpoch {
    scale_bits: u32,
    mono_font: Font,
    ui_font: Font,
    text_size: u32,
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
const STYLE_UI: u8 = 1;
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
    fn sync(&mut self, scale: f32, text: &Text, ui: &Text) -> bool {
        let next = TextEpoch {
            scale_bits: scale.to_bits(),
            mono_font: text.font.clone(),
            ui_font: ui.font.clone(),
            text_size: f32::from(text.size).to_bits(),
            ui_size: f32::from(ui.size).to_bits(),
        };
        if self.epoch.as_ref() != Some(&next) {
            self.buckets.clear();
            self.epoch = Some(next);
            return true;
        }
        false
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
        let height = style.size * 1.4;
        let position = point(anchor.x - line.width * align, anchor.y - height * 0.5);
        let _ = line.paint(position, height, TextAlign::Left, None, window, cx);
    }
}

#[derive(PartialEq)]
struct CrosshairKey {
    index: usize,
    x_bits: u64,
    wall: bool,
    visible_mask: u8,
    compact: bool,
    text_color: [u32; 4],
    colors: [[u32; 4]; 8],
}

struct CrosshairCache {
    key: CrosshairKey,
    time_line: ShapedLine,
    value_lines: [Option<ShapedLine>; 8],
}

#[derive(Default)]
pub(super) struct Buffer {
    main: Texture,
    navigation: Texture,
    text: TextCache,
    crosshair: Option<CrosshairCache>,
    labels_locale: Option<&'static str>,
    labels: [SharedString; 8],
    scratch: String,
}

impl Buffer {
    pub(super) fn release(&mut self, cx: &mut App) {
        for texture in [&mut self.main, &mut self.navigation] {
            if let Some((_, _, image)) = texture.cached.take() {
                cx.drop_image(image, None);
            }
            texture.last_render = None;
            texture.last_scale = 0.;
        }
        self.text.clear();
        self.crosshair = None;
        self.scratch.clear();
    }
}

impl Texture {
    fn matches(&self, plot: &Plot, end_index: usize) -> bool {
        self.cached
            .as_ref()
            .is_some_and(|(old, n, _)| old == plot && *n == end_index)
    }

    // During live recording at high sample counts (400k+ pts), each 16 ms tick
    // advances the full-view right edge by < 0.05 physical pixels. Reuse the
    // cached texture while the right edge moves less than `min_px` and less
    // than `max_age_ms` has elapsed, always re-rendering immediately on any
    // user gesture, zoom, pan, pause, resize, reset, or trace/scale change.
    fn live_fresh(&self, plot: &Plot, enabled: bool, min_px: f64, max_age_ms: u64) -> bool {
        if !enabled {
            return false;
        }
        let Some((old, _, _)) = &self.cached else {
            return false;
        };
        if old.width != plot.width
            || old.height != plot.height
            || old.start != plot.start
            || old.traces != plot.traces
            || plot.end < old.end
        {
            return false;
        }
        if self
            .last_render
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(max_age_ms))
        {
            return false;
        }
        let span = (plot.end - plot.start).max(1e-9);
        let delta_px = (plot.end - old.end) / span * plot.width as f64;
        delta_px < min_px
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        plot: Plot,
        data: &Recording,
        bounds: Rect,
        window: &mut Window,
        pending: Option<Pending>,
        pace_live: bool,
        min_px: f64,
        max_age_ms: u64,
    ) {
        self.last_scale = window.scale_factor();
        if data.is_empty() {
            return;
        }
        #[cfg(feature = "bench-window")]
        let mut raster = Duration::ZERO;
        let end_index = (data.window(plot.start, plot.end).end + 1).min(data.len());
        if !self.matches(&plot, end_index) && !self.live_fresh(&plot, pace_live, min_px, max_age_ms)
        {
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
            self.last_render = Some(Instant::now());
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

const STEPS: usize = 6;
// Physical minimum tick steps for [V, A, W, °C] so unloaded sensor noise
// (e.g. 0.5 mA / 9 µW) never zooms into 6-char scientific notation that
// overflows or collides inside the fixed two-column axis gutters.
const MIN_STEPS: [f64; 4] = [0.1, 0.01, 0.01, 1.];

fn axis(stats: Stats, headroom: f64, offset: f64, fallback: f64, min_step: f64) -> Axis {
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
    let estimate = ((below / negatives.max(1.)).max(above / (STEPS as f64 - negatives).max(1.))
        * (1. + headroom))
        .max(min_step);
    let order = 10f64.powf(estimate.log10().floor());
    let step = if order < 0.1 {
        // Keep sub-0.1 steps to 2 decimal places (0.01..0.09) so even signed
        // ticks like -0.06 stay within 5 characters and never clip the gutter.
        (estimate / order).ceil() * order
    } else {
        (estimate / order * 2.).ceil() * order / 2.
    };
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

fn write_number(buf: &mut String, value: f64, step: f64) {
    buf.clear();
    let step = step.abs();
    if value.abs() < (step * 1e-6).max(1e-12) {
        buf.push('0');
        return;
    }
    if value.abs() >= 10000. || (step < 0.001 && value.abs() < 0.001) {
        let _ = write!(buf, "{value:.1e}");
        return;
    }
    let precision = if step >= 10. {
        0
    } else if step >= 1. {
        1
    } else if step >= 0.01 {
        2
    } else {
        3
    };
    let _ = write!(buf, "{value:.precision$}");
    if buf.contains('.') {
        let len = buf.trim_end_matches('0').trim_end_matches('.').len();
        buf.truncate(len);
    }
    if buf == "-0" {
        buf.clear();
        buf.push('0');
    }
}

fn write_duration(buf: &mut String, seconds: f64) {
    buf.clear();
    let tenths = (seconds * 10.).round() as u64;
    let _ = write!(
        buf,
        "{:02}:{:02}:{:02}.{}",
        tenths / 36000,
        tenths / 600 % 60,
        tenths / 10 % 60,
        tenths % 10
    );
}

fn write_time_label(buf: &mut String, data: &Recording, x: f64, wall: bool) {
    if wall {
        if let Some(index) = data.nearest(x) {
            let p = data.at(index);
            if p.wall_ms.is_finite() && p.wall_ms > 0. {
                let ms = (p.wall_ms + (x - p.x) * 1000.).round() as i64;
                if let Some(dt) = chrono::DateTime::from_timestamp_millis(ms) {
                    buf.clear();
                    let _ = write!(
                        buf,
                        "{}",
                        dt.with_timezone(&chrono::Local).format("%H:%M:%S%.3f")
                    );
                    return;
                }
            }
        }
    }
    write_duration(buf, x);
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

pub(super) struct Frame {
    s: Skin,
    overview: bool,
    pace_live: bool,
    range: Axis,
    domain: Axis,
    auto_width: bool,
    traces: [Trace; 8],
    cursor: Option<(usize, Point<Pixels>)>,
    wall: bool,
    text: Text,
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
                [24., 6., 120., 60.][i],
                MIN_STEPS[i],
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
        let live_idle = view.recording
            && !view.chart.dragging.is_some_and(Gesture::is_active)
            && view.chart.frozen.is_none()
            && view.chart.last_wheel.is_none();
        let pace_live = if overview {
            live_idle
        } else {
            live_idle && view.chart.view.is_none()
        };
        let cursor = if overview {
            None
        } else {
            view.chart.resolve_cursor(&view.data)
        };
        if cursor.is_some() {
            let mut buffer = view.chart.buffer.borrow_mut();
            if buffer.labels_locale != Some(view.prefs.locale) {
                buffer.labels = LABELS.map(|name| view.t(name).into());
                buffer.labels_locale = Some(view.prefs.locale);
            }
        }
        let mut frame = Self {
            s,
            overview,
            pace_live,
            range,
            traces,
            cursor,
            wall: prefs.flag("useSystemTime"),
            domain: view.chart.overview_range(&view.data),
            auto_width: !overview && prefs.flag("chartAutoLineWidth"),
            text: Text {
                font: font(view.mono()),
                size: s.p(12.),
            },
            pending: None,
            ui: Text {
                font: font(view.ui_font()),
                size: s.p(11.),
            },
        };
        // Prepare overview rasterization off the UI thread so 400k-3.6M live
        // overview refreshes never block the main thread synchronously.
        if overview && !view.data.is_empty() {
            let area = view.chart.overview.get();
            if area.size.width > px(0.) && area.size.height > px(0.) {
                let mut buffer = view.chart.buffer.borrow_mut();
                let scale = buffer.navigation.last_scale;
                if scale > 0. {
                    let plot = frame.spec(&view.data, area, scale);
                    let end_index =
                        (view.data.window(plot.start, plot.end).end + 1).min(view.data.len());
                    let texture = &mut buffer.navigation;
                    if !texture.matches(&plot, end_index)
                        && !texture.live_fresh(&plot, pace_live, 1.0, 500)
                    {
                        frame.pending = texture
                            .painter
                            .prepare_background(view.chart.snapshot(&view.data), plot);
                    }
                }
            }
        }
        frame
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
        if !texture.matches(&plot, end_index)
            && !texture.live_fresh(&plot, self.pace_live, 0.25, 100)
        {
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
        // Fixed deterministic inset matching 6551328 guarantees that async
        // Frame::prepare() matches the final plot Rect without cache misses.
        let area = if self.overview {
            bounds
        } else {
            let inset = s.p(92.).min(bounds.size.width * 0.23);
            Bounds::new(
                point(bounds.left() + inset, bounds.top() + s.p(28.)),
                size(
                    (bounds.size.width - inset * 2.).max(px(1.)),
                    (bounds.size.height - s.p(63.)).max(px(1.)),
                ),
            )
        };
        if area.size.width <= px(0.) || area.size.height <= px(0.) {
            return area;
        }
        let scale = window.scale_factor();
        if self.overview {
            window.paint_quad(fill(area, s.plot_bg).corner_radii(s.p(6.)));
        } else {
            if buffer.text.sync(scale, &self.text, &self.ui) {
                buffer.crosshair = None;
            }
            window.paint_quad(fill(area, s.plot_bg));
            self.axes(
                area,
                data,
                &mut buffer.text,
                &mut buffer.scratch,
                window,
                cx,
            );
        }
        let plot = self.spec(data, area, scale);
        if self.overview {
            buffer.navigation.draw(
                plot,
                data,
                area,
                window,
                self.pending.take(),
                self.pace_live,
                1.0,
                500,
            );
            if data.len() > 1 {
                self.handles(area, plot.start, plot.end, window);
            }
        } else {
            buffer.main.draw(
                plot,
                data,
                area,
                window,
                self.pending.take(),
                self.pace_live,
                0.25,
                100,
            );
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                self.markers(
                    area,
                    data,
                    &mut buffer.text,
                    &mut buffer.scratch,
                    window,
                    cx,
                );
                if let Some((index, pointer)) = self.cursor.filter(|(i, _)| *i < data.len()) {
                    self.crosshair(area, data, index, pointer, buffer, window, cx);
                }
            });
        }
        area
    }

    fn axes(
        &self,
        area: Rect,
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
        let cols = (f32::from(width) / f32::from(s.p(if self.wall { 126. } else { 106. })))
            .clamp(1., 12.) as usize;
        let line = px(1. / w.scale_factor());
        for i in 0..=cols {
            let x = area.left() + width * (i as f32 / cols as f32);
            w.paint_quad(fill(
                Bounds::new(point(x, area.top()), size(line, height)),
                s.line,
            ));
            if data.is_empty() {
                continue;
            }
            let value = left + (right - left) * i as f64 / cols as f64;
            if !self.wall && right - left < 2. {
                scratch.clear();
                let _ = write!(scratch, "{value:.3} s");
            } else {
                write_time_label(scratch, data, value, self.wall);
            }
            text_cache.draw(
                STYLE_TEXT,
                &self.text,
                scratch,
                point(x, area.bottom() + s.p(19.)),
                0.5,
                s.muted,
                w,
                cx,
            );
        }
        for row in 0..=STEPS {
            let y = area.bottom() - height * (row as f32 / STEPS as f32);
            w.paint_quad(fill(
                Bounds::new(point(area.left(), y), size(width, line)),
                s.line,
            ));
            if row < STEPS && height > s.p(250.) {
                let mid = y - height / (STEPS as f32 * 2.);
                w.paint_quad(fill(
                    Bounds::new(point(area.left(), mid), size(width, line)),
                    s.grid,
                ));
            }
            if height < s.p(108.) && row % 2 != 0 {
                continue;
            }
            for i in 0..4 {
                if self.traces[i].width == 0.
                    && !(i == 0 && self.traces[4..].iter().any(|t| t.width > 0.))
                {
                    continue;
                }
                let trace = &self.traces[i];
                let step = (trace.max - trace.min) / STEPS as f64;
                let value = trace.min + step * row as f64;
                let (x, align) = match i {
                    0 => (area.left() - s.p(10.), 1.),
                    1 => (area.left() - s.p(53.), 1.),
                    2 => (area.right() + s.p(10.), 0.),
                    _ => (area.right() + s.p(53.), 0.),
                };
                if row == 0 {
                    text_cache.draw(
                        STYLE_TEXT,
                        &self.text,
                        UNITS[i],
                        point(x, area.top() - s.p(18.)),
                        align,
                        s.colors[i],
                        w,
                        cx,
                    );
                }
                write_number(scratch, value, step);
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
        let project = |x| area.left() + area.size.width * ((x - start) / (end - start)) as f32;
        let a = project(self.range.0);
        let b = project(self.range.1);
        let dim = s.panel.opacity(0.74);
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
        let selected = Bounds::new(
            point(a, area.top()),
            size((b - a).max(px(1.)), area.size.height),
        );
        w.paint_quad(
            fill(selected, s.hot.opacity(0.05))
                .corner_radii(s.p(6.))
                .border_widths(px(1.))
                .border_color(s.hot.opacity(0.4)),
        );
        for x in [a, b] {
            let handle = Bounds::new(
                point(
                    (x - s.p(5.)).max(area.left()).min(area.right() - s.p(10.)),
                    area.top(),
                ),
                size(s.p(10.), area.size.height),
            );
            w.paint_quad(fill(handle, s.hot).corner_radii(s.p(4.)));
            for offset in [-1.5, 0.5] {
                w.paint_quad(fill(
                    Bounds::new(
                        point(handle.center().x + s.p(offset), area.center().y - s.p(5.)),
                        size(s.p(1.), s.p(10.)),
                    ),
                    s.on_accent,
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
        let (left, right) = self.range;
        let mut next = [area.left(); 3];
        let mut last_line = area.left() - px(1.);
        for (&index, label) in data.markers.range(data.window(left, right)) {
            let x =
                area.left() + area.size.width * ((data.x(index) - left) / (right - left)) as f32;
            if x - last_line >= px(1.) {
                w.paint_quad(fill(
                    Bounds::new(point(x, area.top()), size(px(1.), area.size.height)),
                    s.hot.opacity(0.45),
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
            let mut line = text_cache.shape(STYLE_UI, &self.ui, scratch, s.hot, w);
            if line.width + s.p(14.) > area.size.width {
                if let Some(end) = line.index_for_x((area.size.width - s.p(28.)).max(px(0.))) {
                    scratch.truncate(end);
                    scratch.push('…');
                    line = text_cache.shape(STYLE_UI, &self.ui, scratch, s.hot, w);
                }
            }
            let width = line.width + s.p(14.);
            let left = (x + s.p(1.)).min(area.right() - width).max(area.left());
            if let Some(lane) = next.iter().position(|&start| left >= start) {
                let top = area.top() + s.p(2. + lane as f32 * 22.);
                let tag = Bounds::new(point(left, top), size(width, s.p(19.)));
                w.paint_quad(fill(tag, s.tint).corner_radii(s.p(4.)));
                let _ = line.paint(
                    point(left + s.p(7.), top),
                    s.p(19.),
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
                next[lane] = left + width + s.p(3.);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn crosshair(
        &self,
        area: Rect,
        data: &Recording,
        index: usize,
        pointer: Point<Pixels>,
        buffer: &mut Buffer,
        w: &mut Window,
        cx: &mut App,
    ) {
        let s = self.s;
        let span = self.range.1 - self.range.0;
        if span <= 0. {
            return;
        }
        let p = data.at(index);
        if p.x < self.range.0 || p.x > self.range.1 {
            return;
        }
        let x = area.left() + area.size.width * ((p.x - self.range.0) / span) as f32;
        w.paint_quad(fill(
            Bounds::new(point(x, area.top()), size(px(1.), area.size.height)),
            s.muted,
        ));
        let mut visible_mask = 0u8;
        let mut count = 0usize;
        for i in 0..8 {
            if self.traces[i].width > 0. && p.values[i].is_finite() {
                visible_mask |= 1 << i;
                count += 1;
            }
        }
        let compact = area.size.height < s.p(64. + count as f32 * 21.);
        let width = s.p(if compact { 206. } else { 174. }).min(area.size.width);
        let height = if compact {
            s.p(28. + count.div_ceil(2) as f32 * 16.)
        } else {
            s.p(39. + count as f32 * 21.)
        };

        // Anchor the floating HUD directly to the pointer's (x, y) inside `area`,
        // flipping cleanly at the right and bottom edges (WebView 22dbc30 parity).
        let pad = s.p(4.);
        let gap = s.p(12.);
        let ptr_x = pointer.x.clamp(area.left(), area.right());
        let ptr_y = pointer.y.clamp(area.top(), area.bottom());
        let left = if area.right() - ptr_x >= width + gap + pad {
            ptr_x + gap
        } else {
            ptr_x - width - gap
        }
        .clamp(
            area.left() + pad,
            (area.right() - width - pad).max(area.left()),
        );
        let top = if area.bottom() - ptr_y >= height + gap + pad {
            ptr_y + gap
        } else {
            ptr_y - height - gap
        }
        .clamp(
            area.top() + pad,
            (area.bottom() - height - pad).max(area.top()),
        );

        for i in 0..8 {
            if visible_mask & (1 << i) == 0 {
                continue;
            }
            let t = &self.traces[i];
            let y =
                area.bottom() - area.size.height * ((p.values[i] - t.min) / (t.max - t.min)) as f32;
            w.paint_quad(
                fill(
                    Bounds::new(point(x - s.p(4.), y - s.p(4.)), size(s.p(8.), s.p(8.))),
                    s.colors[i],
                )
                .corner_radii(s.p(4.))
                .border_widths(s.p(1.5))
                .border_color(s.surface),
            );
        }
        let box_rect = Bounds::new(point(left, top), size(width, height));
        w.paint_quad(
            fill(box_rect, s.surface.opacity(0.98))
                .border_widths(px(1.))
                .border_color(s.line)
                .corner_radii(s.p(8.)),
        );

        // Cache transient crosshair ShapedLines separately from TextCache so
        // hovering never evicts axis ticks and vertical moves do zero shaping.
        let key = CrosshairKey {
            index,
            x_bits: p.x.to_bits(),
            wall: self.wall,
            visible_mask,
            compact,
            text_color: color_key(s.text),
            colors: s.colors.map(color_key),
        };
        if buffer.crosshair.as_ref().is_none_or(|c| c.key != key) {
            write_time_label(&mut buffer.scratch, data, p.x, self.wall);
            let time_line = self.text.line(buffer.scratch.clone(), s.text, w);
            let value_lines = std::array::from_fn(|i| {
                if visible_mask & (1 << i) == 0 {
                    return None;
                }
                buffer.scratch.clear();
                let _ = write!(&mut buffer.scratch, "{:.4} {}", p.values[i], UNITS[i]);
                let color = if compact { s.colors[i] } else { s.text };
                Some(self.text.line(buffer.scratch.clone(), color, w))
            });
            buffer.crosshair = Some(CrosshairCache {
                key,
                time_line,
                value_lines,
            });
        }
        let Some(cached) = buffer.crosshair.as_ref() else {
            return;
        };
        let line_h = self.text.size * 1.4;
        let time_anchor = point(left + s.p(12.), top + s.p(if compact { 12. } else { 18. }));
        let _ = cached.time_line.paint(
            point(time_anchor.x, time_anchor.y - line_h * 0.5),
            line_h,
            TextAlign::Left,
            None,
            w,
            cx,
        );
        let mut n = 0usize;
        for i in 0..8 {
            if visible_mask & (1 << i) == 0 {
                continue;
            }
            if compact {
                let col_x = left + width * ((n % 2 + 1) as f32 * 0.5) - s.p(8.);
                let y = top + s.p(29. + (n / 2) as f32 * 16.);
                if let Some(val) = &cached.value_lines[i] {
                    let _ = val.paint(
                        point(col_x - val.width, y - line_h * 0.5),
                        line_h,
                        TextAlign::Left,
                        None,
                        w,
                        cx,
                    );
                }
                n += 1;
                continue;
            }
            let y = top + s.p(41. + n as f32 * 21.);
            buffer.text.draw(
                STYLE_UI,
                &self.ui,
                &buffer.labels[i],
                point(left + s.p(12.), y),
                0.,
                s.colors[i],
                w,
                cx,
            );
            if let Some(val) = &cached.value_lines[i] {
                let _ = val.paint(
                    point(left + width - s.p(12.) - val.width, y - line_h * 0.5),
                    line_h,
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
            }
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{axis, write_number, Axis, Stats, MIN_STEPS, STEPS};

    fn stats(min: f64, max: f64) -> Stats {
        Stats {
            count: 100,
            min,
            max,
            sum: (min + max) * 50.,
        }
    }

    fn formatted_ticks(range: Axis) -> Vec<String> {
        let step = (range.1 - range.0) / STEPS as f64;
        let mut buf = String::new();
        (0..=STEPS)
            .map(|row| {
                write_number(&mut buf, range.0 + step * row as f64, step);
                buf.clone()
            })
            .collect()
    }

    #[test]
    fn axis_ticks_fit_fixed_gutter_across_unloaded_small_signed_and_high_loads() {
        let fallbacks = [24., 6., 120., 60.];
        let cases = [
            // Unloaded real KM003C noise
            (0, 0.0032, 0.0036, 0.),
            (1, 0.0002, 0.0005, 0.),
            (2, 1e-6, 9e-6, 0.),
            (3, 24.0, 24.1, 0.),
            // Unloaded bidirectional noise around zero & near-zero temp
            (1, -0.0003, 0.0003, 0.),
            (3, 0.0, 0.001, 0.),
            // Small real loads & negative signed current
            (0, 0.0, 0.5, 0.),
            (1, 0.0, 0.01, 0.),
            (1, -0.01, 0.0, 0.),
            (1, -0.05, 0.0, 0.),
            (1, -0.05, 0.05, 0.),
            (1, -2.0, 2.0, 0.),
            (2, 0.0, 0.05, 0.),
            // High EPR loads & extreme span
            (0, 0.0, 48.0, 0.),
            (1, 0.0, 10.0, 0.),
            (2, 0.0001, 240.0, 0.),
            // Non-zero curve nudge offset must not emit "-0" or micro scientific ticks
            (2, 0.0, 0.05, 0.17),
            (1, -0.05, 0.05, -0.23),
        ];
        for (ch, min, max, offset) in cases {
            let range = axis(stats(min, max), 0.25, offset, fallbacks[ch], MIN_STEPS[ch]);
            let ticks = formatted_ticks(range);
            for tick in &ticks {
                assert!(
                    tick.len() <= 5 && !tick.contains('e') && tick != "-0",
                    "ch={ch} [{min}..{max}] off={offset} produced overflowing/invalid tick {tick:?} in {ticks:?}"
                );
            }
        }

        // Exact unloaded KM003C ranges: crisp fixed-decimal labels, never scientific notation.
        assert_eq!(
            formatted_ticks(axis(stats(0.0032, 0.0036), 0.25, 0., 24., MIN_STEPS[0])),
            ["0", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6"]
        );
        assert_eq!(
            formatted_ticks(axis(stats(0.0002, 0.0005), 0.25, 0., 6., MIN_STEPS[1])),
            ["0", "0.01", "0.02", "0.03", "0.04", "0.05", "0.06"]
        );
        assert_eq!(
            formatted_ticks(axis(stats(1e-6, 9e-6), 0.25, 0., 120., MIN_STEPS[2])),
            ["0", "0.01", "0.02", "0.03", "0.04", "0.05", "0.06"]
        );
    }
}
