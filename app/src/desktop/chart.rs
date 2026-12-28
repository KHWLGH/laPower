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
        active: bool,
    },
    Start {
        from: Pixels,
        end: f64,
        offset: f64,
        active: bool,
    },
    End {
        from: Pixels,
        start: f64,
        offset: f64,
        active: bool,
    },
}

impl Gesture {
    fn is_active(self) -> bool {
        match self {
            Self::Resize { .. } => true,
            Self::Pan { active, .. } | Self::Start { active, .. } | Self::End { active, .. } => {
                active
            }
        }
    }

    fn is_panning(self) -> bool {
        matches!(self, Self::Pan { active: true, .. })
    }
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
    pub cursor: Option<usize>,
    pub(super) pointer: Option<Point<Pixels>>,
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
        self.pointer = None;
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

    pub(super) fn is_dragging(&self) -> bool {
        self.dragging.is_some_and(Gesture::is_active)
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

    pub(super) fn resolve_cursor(&self, data: &Recording) -> Option<(usize, Point<Pixels>)> {
        if self.cursor.is_none() || self.dragging.is_some_and(Gesture::is_active) || data.is_empty()
        {
            return None;
        }
        let pos = self.pointer?;
        let bounds = self.plot.get();
        if !bounds.contains(&pos) {
            return None;
        }
        let (left, right) = self.range(data);
        let index = data.nearest(left + fraction(pos.x, bounds) * (right - left))?;
        Some((index, pos))
    }

    pub(super) fn sync_cursor(&mut self, data: &Recording) {
        if self.cursor.is_none() || self.dragging.is_some_and(Gesture::is_active) {
            self.pointer = None;
            self.cursor = None;
            return;
        }
        if let Some((index, _)) = self.resolve_cursor(data) {
            self.cursor = Some(index);
        } else {
            self.cursor = None;
            self.pointer = None;
        }
    }

    pub fn follow(&mut self, data: &Recording, recording: bool) {
        if self.pinned
            && self.frozen.is_none()
            && !self.dragging.is_some_and(Gesture::is_active)
            && recording
        {
            if let Some((a, b)) = self.view {
                let (start, end) = domain(data);
                self.view = Some(((end - (b - a)).max(start), end));
            }
        }
        self.sync_cursor(data);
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

    // Match WebView `settleNavigatorWindow`: snap edges within 2 logical pixels
    // of the recording boundaries so dragging back to the tail reliably resumes
    // live `follow` (or `full`) mode instead of leaving the chart stuck frozen.
    fn snap_edges(&mut self, data: &Recording, gesture: Gesture, scale: f32) {
        let Some((mut left, mut right)) = self.view else {
            return;
        };
        let (a, b) = self.overview_range(data);
        let data_span = b - a;
        let win_span = (right - left).max(0.);
        if data_span <= 0. || win_span <= 0. {
            return;
        }
        let (width, snap_start, snap_end) = match gesture {
            Gesture::Start { .. } => (self.overview.get().size.width, true, false),
            Gesture::End { .. } => (self.overview.get().size.width, false, true),
            Gesture::Pan { overview, .. } => (
                if overview {
                    self.overview.get().size.width
                } else {
                    self.plot.get().size.width
                },
                true,
                true,
            ),
            Gesture::Resize { .. } => return,
        };
        let width_px = f32::from(width);
        if width_px <= 1. {
            return;
        }
        let px_span = if matches!(
            gesture,
            Gesture::Pan {
                overview: false,
                ..
            }
        ) {
            win_span
        } else {
            data_span
        };
        let sec_per_px = px_span / f64::from(width_px);
        let px_tol = (sec_per_px * f64::from(2. * scale))
            .min(data_span * 0.005)
            .min(win_span * 0.1)
            .max(1e-6);
        let at_start = snap_start && left <= a + px_tol;
        let at_end = snap_end && right >= b - px_tol;
        if at_start && at_end {
            self.select(data, a, b);
        } else if at_end {
            if matches!(gesture, Gesture::End { .. }) {
                right = b;
            } else {
                left = (b - win_span).max(a);
                right = b;
            }
            self.select(data, left, right);
        } else if at_start {
            if matches!(gesture, Gesture::Start { .. }) {
                left = a;
            } else {
                left = a;
                right = (a + win_span).min(b);
            }
            self.select(data, left, right);
        }
    }

    fn hover(&mut self, position: Point<Pixels>, data: &Recording) -> bool {
        let bounds = self.plot.get();
        let (next_cursor, next_pointer) =
            if bounds.contains(&position) && !self.dragging.is_some_and(Gesture::is_active) {
                let (left, right) = self.range(data);
                let index = data.nearest(left + fraction(position.x, bounds) * (right - left));
                let quantized = point(
                    px(f32::from(position.x).round()),
                    px(f32::from(position.y).round()),
                );
                (index, index.map(|_| quantized))
            } else {
                (None, None)
            };
        let changed = self.cursor != next_cursor || self.pointer != next_pointer;
        self.cursor = next_cursor;
        self.pointer = next_pointer;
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
        _window: &mut Window,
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
        let pan_threshold = self.skin.p(3.);
        let mut active_drag = false;
        match chart.dragging {
            Some(Gesture::Resize { from, width }) => {
                let width = width + f32::from(x - from) / self.skin.scale;
                self.prefs.values["realtimePanelWidth"] = width.round().clamp(200., 360.).into();
                active_drag = true;
            }
            Some(Gesture::Start {
                from,
                mut end,
                mut offset,
                active,
            }) => {
                if !active {
                    if (x - from).abs() <= px(0.) {
                        return;
                    }
                    let (left, right) = chart.range(&self.data);
                    chart.cursor = None;
                    chart.pointer = None;
                    chart.begin_navigation(&self.data);
                    let (a, b) = chart.overview_range(&self.data);
                    let from_time = a + (b - a) * fraction(from, chart.overview.get());
                    end = right;
                    offset = left - from_time;
                    chart.dragging = Some(Gesture::Start {
                        from,
                        end,
                        offset,
                        active: true,
                    });
                }
                let (a, b) = chart.overview_range(&self.data);
                let mouse_time = a + (b - a) * fraction(x, chart.overview.get());
                chart.select(&self.data, (mouse_time + offset).min(end - 0.001), end);
                active_drag = true;
            }
            Some(Gesture::End {
                from,
                mut start,
                mut offset,
                active,
            }) => {
                if !active {
                    if (x - from).abs() <= px(0.) {
                        return;
                    }
                    let (left, right) = chart.range(&self.data);
                    chart.cursor = None;
                    chart.pointer = None;
                    chart.begin_navigation(&self.data);
                    let (a, b) = chart.overview_range(&self.data);
                    let from_time = a + (b - a) * fraction(from, chart.overview.get());
                    start = left;
                    offset = right - from_time;
                    chart.dragging = Some(Gesture::End {
                        from,
                        start,
                        offset,
                        active: true,
                    });
                }
                let (a, b) = chart.overview_range(&self.data);
                let mouse_time = a + (b - a) * fraction(x, chart.overview.get());
                chart.select(&self.data, start, (mouse_time + offset).max(start + 0.001));
                active_drag = true;
            }
            Some(Gesture::Pan {
                from,
                mut window,
                overview,
                active,
            }) => {
                if !active {
                    let threshold = if overview { px(1.) } else { pan_threshold };
                    if (x - from).abs() < threshold {
                        return;
                    }
                    window = chart.range(&self.data);
                    chart.cursor = None;
                    chart.pointer = None;
                    chart.begin_navigation(&self.data);
                    chart.dragging = Some(Gesture::Pan {
                        from,
                        window,
                        overview,
                        active: true,
                    });
                }
                let (a, b) = chart.overview_range(&self.data);
                let (left, right) = window;
                let (length, width) = if overview {
                    (b - a, chart.overview.get().size.width)
                } else {
                    (left - right, chart.plot.get().size.width)
                };
                let shift = length * f64::from(f32::from(x - from) / f32::from(width).max(1.));
                chart.select(&self.data, left + shift, right + shift);
                active_drag = true;
            }
            None => {
                if !chart.hover(event.position, &self.data) {
                    return;
                }
            }
        }
        let _ = active_drag;
        // Pure VSync-driven rendering during continuous mouse drag and hover:
        // never run synchronous unpresented `window.draw(cx)` inside `WM_MOUSEMOVE`,
        // which starves Win32 `WM_PAINT` (`SwapChain::Present`) on 125-1000 Hz
        // mice and 200% HiDPI canvases.
        cx.notify();
    }

    // Coalesce discrete wheel changes within a dispatch, then let GPUI present
    // the latest scene without stalling on high-rate scroll bursts.
    fn prepare_gesture_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.notify();
        let pending = self.chart.frame_requested.clone();
        if pending.replace(true) {
            return;
        }
        window.defer(cx, move |window, cx| {
            window.draw(cx).clear(cx);
            pending.set(false);
        });
    }

    pub(super) fn finish_gesture(&mut self, cx: &mut Context<Self>) {
        if let Some(gesture) = self.chart.dragging.take() {
            if !gesture.is_active() {
                return;
            }
            if matches!(gesture, Gesture::Resize { .. }) {
                self.save(cx);
            } else {
                self.chart.snap_edges(&self.data, gesture, self.skin.scale);
            }
            if self.chart.last_wheel.is_none() {
                self.chart.settle_navigation(&self.data, self.recording);
            }
            self.chart.last_stats = None;
            self.update_range_stats(cx);
            if self.feed.dirty.load(Ordering::Acquire) {
                self.sync_snapshot(true, cx);
            } else {
                cx.notify();
            }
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
        if !overview {
            // Never freeze live recording or clear crosshair on an unzoomed click
            // or before the pointer crosses the 3px drag threshold (WebView parity).
            if self.chart.view.is_none() {
                return;
            }
            self.chart.dragging = Some(Gesture::Pan {
                from,
                window: (left, right),
                overview: false,
                active: false,
            });
            return;
        }
        let bounds = self.chart.overview.get();
        let (a, b) = self.chart.overview_range(&self.data);
        let time = a + fraction(from, bounds) * (b - a);
        let radius =
            (b - a) * f64::from(f32::from(self.skin.p(10.)) / f32::from(bounds.size.width).max(1.));
        let gesture =
            if time >= left - radius && time <= left + radius && time < (left + right) / 2. {
                Gesture::Start {
                    from,
                    end: right,
                    offset: left - time,
                    active: false,
                }
            } else if time >= right - radius && time <= right + radius {
                Gesture::End {
                    from,
                    start: left,
                    offset: right - time,
                    active: false,
                }
            } else if self.chart.view.is_some() && time > left + radius && time < right - radius {
                Gesture::Pan {
                    from,
                    window: (left, right),
                    overview: true,
                    active: false,
                }
            } else {
                // Ignore clicks on unselected outer track or unzoomed overview middle.
                return;
            };
        self.chart.dragging = Some(gesture);
    }

    fn wheel(
        &mut self,
        event: &ScrollEvent,
        overview: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.len() < 2 || self.chart.dragging.is_some_and(Gesture::is_active) {
            return;
        }
        let delta = f32::from(event.delta.pixel_delta(self.skin.p(15.)).y);
        if delta == 0. {
            return;
        }
        self.chart.dragging = None;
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
        if chart.view.is_none() {
            // Immediately resume live full-view tracking when zoomed all the way out.
            chart.last_wheel = None;
            chart.settle_navigation(&self.data, self.recording);
            chart.last_stats = None;
            self.update_range_stats(cx);
            cx.stop_propagation();
            self.prepare_gesture_frame(window, cx);
            return;
        }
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
                    if !this.chart.dragging.is_some_and(Gesture::is_active) {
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
        let panning = self.chart.dragging.is_some_and(Gesture::is_panning);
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
                        b.cursor(if panning {
                            CursorStyle::ClosedHand
                        } else {
                            CursorStyle::ResizeLeftRight
                        })
                    })
            })
            .when(!overview, |b| {
                b.flex_1().when(!empty, |b| {
                    b.cursor(if panning {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::Crosshair
                    })
                })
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

#[cfg(test)]
mod tests {
    use super::{Chart, Gesture};
    use crate::recording::{Point, Recording};
    use gpui::{point, px, size, Bounds};

    fn sample_recording(count: usize) -> Recording {
        let mut data = Recording::default();
        for i in 0..count {
            let x = i as f64;
            data.push(Point {
                x,
                wall_ms: x * 1000.,
                values: [5., 1., 5., 25., 0., 0., 0., 0.],
                interval_ms: 1000.,
                segment: 1.,
                magnitude: f64::NAN,
            });
        }
        data
    }

    #[test]
    fn pending_pan_never_freezes_follow_and_two_px_edge_snap_resumes_live_modes() {
        let mut data = sample_recording(1000);
        let mut chart = Chart::default();
        chart
            .overview
            .set(Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(43.))));
        chart.plot.set(Bounds::new(
            point(px(0.), px(0.)),
            size(px(1000.), px(400.)),
        ));

        // Zoomed follow window: pending (inactive) click must not block live follow.
        chart.select(&data, 800., 999.);
        assert!(chart.pinned);
        chart.dragging = Some(Gesture::Pan {
            from: px(500.),
            window: (800., 999.),
            overview: false,
            active: false,
        });
        data.push(Point {
            x: 1000.,
            wall_ms: 1_000_000.,
            values: [5., 1., 5., 25., 0., 0., 0., 0.],
            interval_ms: 1000.,
            segment: 1.,
            magnitude: f64::NAN,
        });
        chart.follow(&data, true);
        assert_eq!(chart.view, Some((801., 1000.)));

        // Releasing right overview handle within 2px (~1.5 s on 1000px / 1000s) snaps back to follow.
        chart.select(&data, 500., 998.5);
        assert!(!chart.pinned);
        chart.snap_edges(
            &data,
            Gesture::End {
                from: px(500.),
                start: 500.,
                offset: 0.,
                active: true,
            },
            1.,
        );
        assert!(chart.pinned);
        assert_eq!(chart.view, Some((500., 1000.)));

        // Releasing left overview handle within 2px of 0 while right is at tail snaps to full (`None`).
        chart.select(&data, 1.5, 1000.);
        assert!(chart.view.is_some());
        chart.snap_edges(
            &data,
            Gesture::Start {
                from: px(50.),
                end: 1000.,
                offset: 0.,
                active: true,
            },
            1.,
        );
        assert_eq!(chart.view, None);
    }

    #[test]
    fn stationary_pointer_reresolves_cursor_as_live_data_advances() {
        let mut data = sample_recording(101);
        let mut chart = Chart::default();
        chart.plot.set(Bounds::new(
            point(px(0.), px(0.)),
            size(px(1000.), px(400.)),
        ));

        // Park mouse at horizontal midpoint (500px -> 50% of 0..=100).
        assert!(chart.hover(point(px(500.), px(180.)), &data));
        assert_eq!(chart.pointer, Some(point(px(500.), px(180.))));
        assert_eq!(chart.cursor, Some(50));

        // Append 100 more live samples (0..=200) without moving the mouse.
        for i in 101..=200 {
            let x = i as f64;
            data.push(Point {
                x,
                wall_ms: x * 1000.,
                values: [5., 1., 5., 25., 0., 0., 0., 0.],
                interval_ms: 1000.,
                segment: 1.,
                magnitude: f64::NAN,
            });
        }
        chart.follow(&data, true);
        // Pointer stays locked at (500, 180) and cursor tracks the live sample under 50% (~100),
        // instead of drifting left with the stale index 50.
        assert_eq!(chart.pointer, Some(point(px(500.), px(180.))));
        assert_eq!(chart.cursor, Some(100));
        assert_eq!(
            chart.resolve_cursor(&data),
            Some((100, point(px(500.), px(180.))))
        );

        // External clear (`dialog.rs`/`menu.rs` sets `cursor = None`) hides crosshair cleanly.
        chart.cursor = None;
        assert_eq!(chart.resolve_cursor(&data), None);
    }
}
