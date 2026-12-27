// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
mod paint;

use super::*;
use crate::recording::Summary;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

type Axis = (f64, f64);
type Rect = Bounds<Pixels>;

pub(super) const SPARK_POINTS: usize = 48;

#[derive(Clone, Copy)]
pub(super) struct Sparkline {
    pub samples: [f32; SPARK_POINTS],
    pub count: usize,
    pub zero: f32,
}

impl Default for Sparkline {
    fn default() -> Self {
        Self {
            samples: [f32::NAN; SPARK_POINTS],
            count: 0,
            zero: 0.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DataKey {
    len: usize,
    last_x_bits: u64,
    start_ms_bits: u64,
    markers_ptr: usize,
    markers_len: usize,
}

impl DataKey {
    fn of(data: &Recording) -> Self {
        Self {
            len: data.len(),
            last_x_bits: data.last_x().to_bits(),
            start_ms_bits: data.start_ms.to_bits(),
            markers_ptr: Arc::as_ptr(&data.markers) as usize,
            markers_len: data.markers.len(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SparkKey {
    len: usize,
    last_x_bits: u64,
    start_ms_bits: u64,
}

impl SparkKey {
    fn of(data: &Recording) -> Self {
        Self {
            len: data.len(),
            last_x_bits: data.last_x().to_bits(),
            start_ms_bits: data.start_ms.to_bits(),
        }
    }
}

struct CachedSparks {
    key: SparkKey,
    at: Instant,
    lines: Arc<[Sparkline; 4]>,
}

#[derive(Clone, Copy)]
enum Gesture {
    Resize {
        from: Pixels,
        width: f32,
    },
    Pan {
        from: Pixels,
        window: Axis,
        overview: bool,
    },
    Start {
        end: f64,
        offset: f64,
    },
    End {
        start: f64,
        offset: f64,
    },
}

#[derive(Default)]
pub(super) struct Chart {
    view: Option<Axis>,
    pinned: bool,
    pub(super) plot: Rc<Cell<Rect>>,
    pub(super) overview: Rc<Cell<Rect>>,
    pub(super) readings_scroll: ScrollHandle,
    buffer: Rc<RefCell<paint::Buffer>>,
    snapshot: RefCell<Option<(DataKey, Arc<Recording>)>>,
    sparks: RefCell<Option<CachedSparks>>,
    dragging: Option<Gesture>,
    pub(super) frozen: Option<Summary>,
    gesture_domain: Option<Axis>,
    last_wheel: Option<Instant>,
    last_stats: Option<Instant>,
    frame_requested: Rc<Cell<bool>>,
    last_drag_frame: Option<Instant>,
    pub cursor: Option<usize>,
    pub summary: Option<(Range<usize>, Summary<4>)>,
    pub computing: bool,
    pub pending_label: Option<String>,
}

fn domain(data: &Recording) -> Axis {
    if data.is_empty() {
        return (0., 1.);
    }
    let start = data.x(0);
    let end = data.last_x().max(start + 0.001);
    if end <= start || !(end - start).is_finite() {
        return (0., 1.);
    }
    (start, end)
}

fn fraction(position: Pixels, bounds: Rect) -> f64 {
    f64::from(f32::from(position - bounds.left()) / f32::from(bounds.size.width).max(1.))
        .clamp(0., 1.)
}

fn compute_sparklines(data: &Recording) -> [Sparkline; 4] {
    let mut out = [Sparkline::default(); 4];
    let n = data.len();
    if n < 2 {
        return out;
    }
    // Sample up to 48 evenly strided points across the trailing 15k samples:
    // O(1) (~1-2 us) regardless of recording length up to 3.6M points.
    let start = n.saturating_sub(15_000);
    let span = n - start;
    let count = span.min(SPARK_POINTS);
    let mut raw = [[f64::NAN; 4]; SPARK_POINTS];
    let mut mins = [f64::INFINITY; 4];
    let mut maxs = [f64::NEG_INFINITY; 4];
    let mut valid = [0usize; 4];

    for (k, slot) in raw[..count].iter_mut().enumerate() {
        let idx = if count <= 1 {
            start
        } else {
            start + (k * (span - 1)) / (count - 1)
        };
        let values = data.at(idx).values;
        for ch in 0..4 {
            let v = values[ch];
            slot[ch] = v;
            if v.is_finite() {
                if v < mins[ch] {
                    mins[ch] = v;
                }
                if v > maxs[ch] {
                    maxs[ch] = v;
                }
                valid[ch] += 1;
            }
        }
    }

    for ch in 0..4 {
        if valid[ch] < 2 {
            continue;
        }
        let lo = mins[ch];
        let hi = maxs[ch];
        let range = hi - lo;
        let (bot, top) = if range < 1e-6 {
            let pad = lo.abs().max(1.) * 0.25;
            ((lo - pad).min(0.), lo + pad)
        } else {
            let pad = range * 0.14;
            let bot = if lo >= 0. {
                (lo - pad).max(0.)
            } else {
                lo - pad
            };
            (bot, hi + pad)
        };
        let inv = 1. / (top - bot).max(1e-9);
        let mut samples = [f32::NAN; SPARK_POINTS];
        for (dst, row) in samples[..count].iter_mut().zip(&raw[..count]) {
            let v = row[ch];
            if v.is_finite() {
                *dst = (((v - bot) * inv) as f32).clamp(0., 1.);
            }
        }
        let zero = (((0. - bot) * inv) as f32).clamp(0., 1.);
        out[ch] = Sparkline {
            samples,
            count,
            zero,
        };
    }
    out
}

impl Chart {
    pub fn clear(&mut self, cx: &mut App) {
        self.buffer.borrow_mut().release(cx);
        *self = Self::default();
    }

    pub fn reset_view(&mut self) {
        self.view = None;
        self.cursor = None;
        self.dragging = None;
        self.pinned = false;
        self.frozen = None;
        self.gesture_domain = None;
        self.summary = None;
    }

    pub(super) fn snapshot(&self, data: &Recording) -> Arc<Recording> {
        let key = DataKey::of(data);
        let mut slot = self.snapshot.borrow_mut();
        if let Some((cached_key, cached)) = slot.as_ref() {
            if *cached_key == key {
                return cached.clone();
            }
        }
        let arc = Arc::new(data.clone());
        *slot = Some((key, arc.clone()));
        arc
    }

    pub(super) fn sparklines(&self, data: &Recording, recording: bool) -> Arc<[Sparkline; 4]> {
        let key = SparkKey::of(data);
        let mut slot = self.sparks.borrow_mut();
        if let Some(cached) = slot.as_ref() {
            if cached.key == key {
                return cached.lines.clone();
            }
            // Pace live sparkline sampling to >= 100 ms during continuous append;
            // update immediately on new session, reset, import, first samples, or pause.
            if recording
                && cached.key.start_ms_bits == key.start_ms_bits
                && key.len >= cached.key.len
                && cached.key.len >= 2
                && cached.at.elapsed() < Duration::from_millis(100)
            {
                return cached.lines.clone();
            }
        }
        let lines = Arc::new(compute_sparklines(data));
        *slot = Some(CachedSparks {
            key,
            at: Instant::now(),
            lines: lines.clone(),
        });
        lines
    }

    fn begin_navigation(&mut self, data: &Recording) {
        self.frozen.get_or_insert(data.summary);
        self.gesture_domain.get_or_insert_with(|| domain(data));
    }

    fn settle_navigation(&mut self, data: &Recording, recording: bool) {
        self.frozen = None;
        self.gesture_domain = None;
        self.follow(data, recording);
    }

    fn overview_range(&self, data: &Recording) -> Axis {
        self.gesture_domain.unwrap_or_else(|| domain(data))
    }

    pub fn range(&self, data: &Recording) -> Axis {
        self.view.unwrap_or_else(|| self.overview_range(data))
    }

    pub fn follow(&mut self, data: &Recording, recording: bool) {
        if self.pinned && self.frozen.is_none() && self.dragging.is_none() && recording {
            if let Some((a, b)) = self.view {
                let (start, end) = domain(data);
                self.view = Some(((end - (b - a)).max(start), end));
            }
        }
    }

    pub(super) fn select(&mut self, data: &Recording, left: f64, right: f64) {
        let (a, b) = self.overview_range(data);
        let span = (right - left).clamp(0.001_f64.min(b - a), b - a);
        let left = left.clamp(a, (b - span).max(a));
        let tolerance = ((b - a) * 1e-4).min(span * 0.01).max(1e-6);
        self.pinned = left + span >= b - tolerance;
        self.view = if span + tolerance >= b - a {
            None
        } else if self.pinned {
            Some((b - span, b))
        } else {
            Some((left, left + span))
        };
    }

    fn hover(&mut self, position: Point<Pixels>, data: &Recording) -> bool {
        let bounds = self.plot.get();
        let next = if bounds.contains(&position) && self.dragging.is_none() {
            let (left, right) = self.range(data);
            data.nearest(left + fraction(position.x, bounds) * (right - left))
        } else {
            None
        };
        let changed = self.cursor != next;
        self.cursor = next;
        changed
    }
}

impl Desktop {
    pub(super) fn update_range_stats(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.flag("statsRange") || self.chart.view.is_none() {
            self.chart.summary = None;
            return;
        }
        if self.chart.computing || self.chart.frozen.is_some() {
            return;
        }
        if self.recording
            && self
                .chart
                .last_stats
                .is_some_and(|t| t.elapsed() < Duration::from_millis(120))
        {
            return;
        }
        let (a, b) = self.chart.range(&self.data);
        let range = self.data.window(a, b);
        if self
            .chart
            .summary
            .as_ref()
            .is_some_and(|(previous, _)| previous == &range)
        {
            return;
        }
        self.chart.last_stats = Some(Instant::now());
        if !self.recording && range.len() <= 8_192 {
            self.chart.summary = Some((range.clone(), self.data.stats(range)));
            return;
        }
        let snapshot = self.chart.snapshot(&self.data);
        let buffer = self.chart.buffer.clone();
        self.chart.computing = true;
        let selected = range.clone();
        self.work(
            cx,
            move || snapshot.stats(selected),
            move |this, stats, cx| {
                if !Rc::ptr_eq(&buffer, &this.chart.buffer) {
                    return;
                }
                this.chart.computing = false;
                if this.prefs.flag("statsRange") {
                    this.chart.summary = Some((range, stats));
                    this.update_range_stats(cx);
                }
            },
        );
    }

    pub(super) fn resize_readings(&mut self, from: Pixels, width: f32) {
        self.chart.dragging = Some(Gesture::Resize { from, width });
    }

    pub(super) fn pointer_moved(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel.is_some() || self.menu.is_some() {
            return;
        }
        if self.page == Page::Settings {
            if event.pressed_button == Some(MouseButton::Left) {
                self.drag_slider(event.position.x, cx);
            } else {
                self.finish_slider(cx);
            }
            return;
        }
        if self.page == Page::Pd {
            self.resize_pd(event, cx);
            return;
        }
        if self.page != Page::Monitor {
            return;
        }
        let chart = &mut self.chart;
        if event.pressed_button != Some(MouseButton::Left) && chart.dragging.is_some() {
            self.finish_gesture(cx);
            return;
        }
        let x = event.position.x;
        let (a, b) = chart.overview_range(&self.data);
        let mouse_time = a + (b - a) * fraction(x, chart.overview.get());
        match chart.dragging {
            Some(Gesture::Resize { from, width }) => {
                let width = width + f32::from(x - from) / self.skin.scale;
                self.prefs.values["realtimePanelWidth"] = width.round().clamp(200., 360.).into();
            }
            Some(Gesture::Start { end, offset }) => {
                chart.select(&self.data, (mouse_time + offset).min(end - 0.001), end)
            }
            Some(Gesture::End { start, offset }) => {
                chart.select(&self.data, start, (mouse_time + offset).max(start + 0.001))
            }
            Some(Gesture::Pan {
                from,
                window: (left, right),
                overview,
            }) => {
                let (length, width) = if overview {
                    (b - a, chart.overview.get().size.width)
                } else {
                    (left - right, chart.plot.get().size.width)
                };
                let shift = length * f64::from(f32::from(x - from) / f32::from(width).max(1.));
                chart.select(&self.data, left + shift, right + shift);
            }
            None => {
                if !chart.hover(event.position, &self.data) {
                    return;
                }
            }
        }
        if chart.dragging.is_some() {
            self.prepare_gesture_frame(window, cx);
        } else {
            cx.notify();
        }
    }

    // Coalesce gesture changes within a dispatch, then let GPUI present the latest scene.
    // Throttle high-polling mice separately so a wheel tick never has to wait for
    // a previous frame's presentation callback. notify also covers the last move.
    fn prepare_gesture_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.chart.dragging.is_some() {
            if self
                .chart
                .last_drag_frame
                .is_some_and(|time| time.elapsed() < Duration::from_millis(4))
            {
                return;
            }
            self.chart.last_drag_frame = Some(Instant::now());
        }
        let pending = self.chart.frame_requested.clone();
        if pending.replace(true) {
            return;
        }
        window.defer(cx, move |window, cx| {
            window.draw(cx).clear(cx);
            pending.set(false);
        });
    }

    fn finish_gesture(&mut self, cx: &mut Context<Self>) {
        if let Some(gesture) = self.chart.dragging.take() {
            self.chart.last_drag_frame = None;
            if matches!(gesture, Gesture::Resize { .. }) {
                self.save(cx);
            }
            if self.chart.last_wheel.is_none() {
                self.chart.settle_navigation(&self.data, self.recording);
            }
            self.chart.last_stats = None;
            self.update_range_stats(cx);
            cx.notify();
        }
    }

    pub(super) fn pointer_up(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scroll_drag.take().is_some() {
            cx.notify();
        }
        self.finish_gesture(cx);
        self.drag_slider(event.position.x, cx);
        self.finish_slider(cx);
        self.pd.resize_start = None;
    }

    fn begin_gesture(&mut self, event: &MouseDownEvent, overview: bool, cx: &mut Context<Self>) {
        if self.data.len() < 2 {
            return;
        }
        if event.click_count == 2 {
            self.chart.reset_view();
            self.chart.last_stats = None;
            self.update_range_stats(cx);
            cx.notify();
            return;
        }
        let (left, right) = self.chart.range(&self.data);
        let from = event.position.x;
        let mut gesture = Gesture::Pan {
            from,
            window: (left, right),
            overview,
        };
        if overview {
            let bounds = self.chart.overview.get();
            let (a, b) = self.chart.overview_range(&self.data);
            let time = a + fraction(from, bounds) * (b - a);
            let radius = (b - a)
                * f64::from(f32::from(self.skin.p(10.)) / f32::from(bounds.size.width).max(1.));
            if time <= left + radius && time < (left + right) / 2. {
                let offset = if time < left - radius {
                    0.
                } else {
                    left - time
                };
                gesture = Gesture::Start { end: right, offset };
                if time < left - radius {
                    self.chart.select(&self.data, time, right);
                }
            } else if time >= right - radius {
                let offset = if time > right + radius {
                    0.
                } else {
                    right - time
                };
                gesture = Gesture::End {
                    start: left,
                    offset,
                };
                if time > right + radius {
                    self.chart.select(&self.data, left, time);
                }
            }
        }
        self.chart.cursor = None;
        self.chart.dragging = Some(gesture);
        self.chart.begin_navigation(&self.data);
        cx.notify();
    }

    fn wheel(
        &mut self,
        event: &ScrollEvent,
        overview: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.len() < 2 || self.chart.dragging.is_some() {
            return;
        }
        let delta = f32::from(event.delta.pixel_delta(self.skin.p(15.)).y);
        if delta == 0. {
            return;
        }
        let chart = &mut self.chart;
        let (a, b) = chart.overview_range(&self.data);
        let (left, right) = chart.range(&self.data);
        let bounds = if overview {
            chart.overview.get()
        } else {
            chart.plot.get()
        };
        let edge = self.skin.p(4.).min(bounds.size.width * 0.25);
        let ratio = if event.position.x <= bounds.left() + edge {
            0.
        } else if event.position.x >= bounds.right() - edge {
            1.
        } else {
            fraction(event.position.x, bounds)
        };
        let center = if overview {
            let target = a + ratio * (b - a);
            ((target - left) / (right - left)).clamp(0., 1.)
        } else if self.recording && (chart.pinned || chart.view.is_none()) {
            1.
        } else {
            ratio
        };
        let minimum = (self.prefs.rate() as f64 * 0.002).max(0.1).min(b - a);
        let span = ((right - left) * (-f64::from(delta) * 0.0015).exp()).clamp(minimum, b - a);
        let start = left + (right - left - span) * center;
        chart.select(&self.data, start, start + span);
        chart.hover(event.position, &self.data);
        chart.begin_navigation(&self.data);
        let start_timer = chart.last_wheel.replace(Instant::now()).is_none();
        cx.stop_propagation();
        self.prepare_gesture_frame(window, cx);
        if !start_timer {
            return;
        }
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            if this
                .update(cx, |this, cx| {
                    if this
                        .chart
                        .last_wheel
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(80))
                    {
                        return false;
                    }
                    this.chart.last_wheel = None;
                    if this.chart.dragging.is_none() {
                        this.chart.settle_navigation(&this.data, this.recording);
                        this.chart.last_stats = None;
                        this.update_range_stats(cx);
                        cx.notify();
                    }
                    true
                })
                .unwrap_or(true)
            {
                break;
            }
        })
        .detach();
    }

    pub(super) fn plot(
        &self,
        overview: bool,
        data: Arc<Recording>,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let s = self.skin;
        let bounds = if overview {
            self.chart.overview.clone()
        } else {
            self.chart.plot.clone()
        };
        let buffer = self.chart.buffer.clone();
        let mut frame = paint::Frame::new(self, overview);
        if !overview && !matches!(self.chart.dragging, Some(Gesture::Resize { .. })) {
            frame.prepare(self, &data, scale);
        }
        let empty = !overview && data.is_empty();
        div()
            .id(if overview { "overview" } else { "plot" })
            .relative()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .when(overview, |b| {
                b.h(s.p(if self.size.height < 390. { 24. } else { 43. }))
                    .flex_none()
                    .when(self.data.len() > 1, |b| {
                        b.cursor(CursorStyle::ResizeLeftRight)
                    })
            })
            .when(!overview, |b| {
                b.flex_1()
                    .when(!empty, |b| b.cursor(CursorStyle::Crosshair))
            })
            .on_scroll(cx.listener(move |this, e, window, cx| this.wheel(e, overview, window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e, _, cx| this.begin_gesture(e, overview, cx)),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |rect, _, window, cx| {
                        let plot = frame.paint(&data, rect, &mut buffer.borrow_mut(), window, cx);
                        bounds.set(plot);
                    },
                )
                .absolute()
                .size_full(),
            )
            .when(empty, |b| {
                b.child(
                    col()
                        .absolute()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .child(
                            col()
                                .items_center()
                                .gap(s.p(5.))
                                .px(s.p(16.))
                                .child(
                                    div()
                                        .text_size(s.p(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(s.muted)
                                        .child(self.t("noDataYet")),
                                )
                                .when(self.size.width >= 560. && self.size.height > 360., |b| {
                                    b.child(div().text_size(s.p(12.)).text_color(s.faint).child(
                                        self.t(if self.connection.connected() {
                                            "startRecording"
                                        } else {
                                            "startHint"
                                        }),
                                    ))
                                })
                                .when(self.size.height >= 440., |b| {
                                    b.child(
                                        s.button(
                                            "empty-import",
                                            "arrow-download",
                                            self.t("importCsv"),
                                            enabled(
                                                !self.files.importing && !self.files.busy,
                                                Kind::Flat,
                                            ),
                                        )
                                        .mt(s.p(4.))
                                        .text_color(s.muted)
                                        .when(
                                            !self.files.importing && !self.files.busy,
                                            |b| {
                                                b.on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation()
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.pick_import(false, cx)
                                                }))
                                            },
                                        ),
                                    )
                                }),
                        ),
                )
            })
    }
}
