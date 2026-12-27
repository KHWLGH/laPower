// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::recording::plot::{Color, Painter, Pending, Plot, Trace};
use crate::recording::Stats;

#[derive(Default)]
struct Texture {
    painter: Painter,
    cached: Option<(Plot, usize, Arc<RenderImage>)>,
}

#[derive(Default)]
pub(super) struct Buffer {
    main: Texture,
    navigation: Texture,
}

impl Buffer {
    pub(super) fn release(&mut self, cx: &mut App) {
        for texture in [&mut self.main, &mut self.navigation] {
            if let Some((_, _, image)) = texture.cached.take() {
                cx.drop_image(image, None);
            }
        }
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

const STEPS: usize = 6;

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
    let order = 10f64.powf(estimate.log10().floor());
    let step = (estimate / order * 2.).ceil() * order / 2.;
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

fn number(value: f64, precision: usize) -> String {
    if value.abs() < 1e-12 {
        return "0".into();
    }
    if value.abs() >= 10000. || value.abs() < 0.001 {
        return format!("{value:.1e}");
    }
    format!("{value:.precision$}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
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

    fn draw(
        &self,
        value: impl Into<SharedString>,
        anchor: Point<Pixels>,
        align: f32,
        color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line = self.line(value, color, window);
        let height = self.size * 1.4;
        let position = point(anchor.x - line.width * align, anchor.y - height * 0.5);
        let _ = line.paint(position, height, TextAlign::Left, None, window, cx);
    }
}

pub(super) struct Frame {
    s: Skin,
    overview: bool,
    range: Axis,
    domain: Axis,
    auto_width: bool,
    traces: [Trace; 8],
    cursor: Option<usize>,
    wall: bool,
    labels: [String; 8],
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
        Self {
            s,
            overview,
            range,
            traces,
            cursor: view.chart.cursor,
            wall: prefs.flag("useSystemTime"),
            domain: view.chart.overview_range(&view.data),
            auto_width: !overview && prefs.flag("chartAutoLineWidth"),
            labels: LABELS.map(|name| view.t(name)),
            text: Text {
                font: font(view.mono()),
                size: s.p(12.),
            },
            pending: None,
            ui: Text {
                font: font(view.ui_font()),
                size: s.p(11.),
            },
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
        if self.overview {
            window.paint_quad(fill(area, s.panel).corner_radii(s.p(6.)));
        } else {
            self.axes(area, data, window, cx);
        }
        let plot = self.spec(data, area, window.scale_factor());
        if self.overview {
            buffer.navigation.draw(plot, data, area, window, None);
            if data.len() > 1 {
                self.handles(area, plot.start, plot.end, window);
            }
        } else {
            buffer
                .main
                .draw(plot, data, area, window, self.pending.take());
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                self.markers(area, data, window, cx);
                if let Some(index) = self.cursor.filter(|i| *i < data.len()) {
                    self.crosshair(area, data, index, window, cx);
                }
            });
        }
        area
    }

    fn axes(&self, area: Rect, data: &Recording, w: &mut Window, cx: &mut App) {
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
            let label = if !self.wall && right - left < 2. {
                format!("{value:.3} s")
            } else {
                shell::time_label(data, value, self.wall)
            };
            self.text.draw(
                label,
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
                let value = trace.min + (trace.max - trace.min) * row as f64 / STEPS as f64;
                let (x, align) = match i {
                    0 => (area.left() - s.p(10.), 1.),
                    1 => (area.left() - s.p(53.), 1.),
                    2 => (area.right() + s.p(10.), 0.),
                    _ => (area.right() + s.p(53.), 0.),
                };
                if row == 0 {
                    self.text.draw(
                        UNITS[i],
                        point(x, area.top() - s.p(18.)),
                        align,
                        s.colors[i],
                        w,
                        cx,
                    );
                }
                self.text
                    .draw(number(value, 3), point(x, y), align, s.colors[i], w, cx);
            }
        }
    }

    fn handles(&self, area: Rect, start: f64, end: f64, w: &mut Window) {
        let s = self.s;
        let project = |x| area.left() + area.size.width * ((x - start) / (end - start)) as f32;
        let a = project(self.range.0);
        let b = project(self.range.1);
        w.paint_quad(fill(
            Bounds::new(area.origin, size(a - area.left(), area.size.height)),
            s.panel.opacity(0.74),
        ));
        w.paint_quad(fill(
            Bounds::new(
                point(b, area.top()),
                size(area.right() - b, area.size.height),
            ),
            s.panel.opacity(0.74),
        ));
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
                    s.ink,
                ));
            }
        }
    }

    fn markers(&self, area: Rect, data: &Recording, w: &mut Window, cx: &mut App) {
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
            let mut short = label.chars().take(24).collect::<String>();
            if short.len() < label.len() {
                short.push('…');
            }
            let mut line = self.ui.line(short.clone(), s.hot, w);
            if line.width + s.p(14.) > area.size.width {
                if let Some(end) = line.index_for_x((area.size.width - s.p(28.)).max(px(0.))) {
                    short.truncate(end);
                    short.push('…');
                    line = self.ui.line(short, s.hot, w);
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

    fn crosshair(&self, area: Rect, data: &Recording, index: usize, w: &mut Window, cx: &mut App) {
        let s = self.s;
        let p = data.at(index);
        let x = area.left()
            + area.size.width * ((p.x - self.range.0) / (self.range.1 - self.range.0)) as f32;
        w.paint_quad(fill(
            Bounds::new(point(x, area.top()), size(px(1.), area.size.height)),
            s.muted,
        ));
        let visible = (0..8).filter(|&i| self.traces[i].width > 0. && p.values[i].is_finite());
        let count = visible.clone().count();
        let compact = area.size.height < s.p(64. + count as f32 * 21.);
        let width = s.p(if compact { 206. } else { 174. }).min(area.size.width);
        let height = if compact {
            s.p(28. + count.div_ceil(2) as f32 * 16.)
        } else {
            s.p(39. + count as f32 * 21.)
        };
        let left = if area.right() - x > width + s.p(24.) {
            x + s.p(12.)
        } else {
            (x - width - s.p(12.)).max(area.left())
        };
        let top = area.top() + s.p(if compact { 3. } else { 22. });
        for i in visible.clone() {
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
        self.text.draw(
            shell::time_label(data, p.x, self.wall),
            point(left + s.p(12.), top + s.p(if compact { 12. } else { 18. })),
            0.,
            s.text,
            w,
            cx,
        );
        for (n, i) in visible.enumerate() {
            if compact {
                let x = left + width * ((n % 2 + 1) as f32 * 0.5) - s.p(8.);
                let y = top + s.p(29. + (n / 2) as f32 * 16.);
                self.text.draw(
                    format!("{:.4} {}", p.values[i], UNITS[i]),
                    point(x, y),
                    1.,
                    s.colors[i],
                    w,
                    cx,
                );
                continue;
            }
            let y = top + s.p(41. + n as f32 * 21.);
            self.ui.draw(
                self.labels[i].clone(),
                point(left + s.p(12.), y),
                0.,
                s.colors[i],
                w,
                cx,
            );
            self.text.draw(
                format!("{:.4} {}", p.values[i], UNITS[i]),
                point(left + width - s.p(12.), y),
                1.,
                s.text,
                w,
                cx,
            );
        }
    }
}
