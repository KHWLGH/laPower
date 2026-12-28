// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::recording::Summary;
use chart::Sparkline;
use menu::OptionRow;
use shell::{duration, time_label, tip};

#[derive(Clone, Copy, PartialEq, Eq)]
struct SidebarKey {
    locale: &'static str,
    dark: bool,
    scale_bits: u32,
    wallpaper: bool,
    colors: [[u32; 4]; 8],
    width_bits: u32,
    height_bits: u32,
    live_bits: [u64; 8],
    stats_bits: [(usize, u64, u64, u64); 4],
    energy_bits: (u64, u64),
    sparks_ptr: usize,
    signed_current: bool,
    temp_on: bool,
    scroll_bits: (u32, u32),
}

impl SidebarKey {
    fn of(
        view: &Desktop,
        width: f32,
        live: Values,
        stats: Summary<4>,
        sparks: &Arc<[Sparkline; 4]>,
    ) -> Self {
        let s = view.skin;
        let scroll_off = view.chart.readings_scroll.offset();
        Self {
            locale: view.prefs.locale,
            dark: s.dark,
            scale_bits: s.scale.to_bits(),
            wallpaper: view.settings.background.is_some(),
            colors: s
                .colors
                .map(|c| [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()]),
            width_bits: width.to_bits(),
            height_bits: view.size.height.to_bits(),
            live_bits: live.map(f64::to_bits),
            stats_bits: stats.signals.map(|st| {
                (
                    st.count,
                    st.min.to_bits(),
                    st.max.to_bits(),
                    st.sum.to_bits(),
                )
            }),
            energy_bits: (stats.energy.wh.to_bits(), stats.energy.mah.to_bits()),
            sparks_ptr: Arc::as_ptr(sparks) as usize,
            signed_current: view.prefs.flag("signedCurrent"),
            temp_on: view.connection.temp_on,
            scroll_bits: (
                f32::from(scroll_off.x).to_bits(),
                f32::from(scroll_off.y).to_bits(),
            ),
        }
    }
}

#[derive(Default)]
struct SidebarLabels {
    channels: [SharedString; 8],
    min: SharedString,
    avg: SharedString,
    max: SharedString,
    min_temp: SharedString,
    max_temp: SharedString,
    connected: SharedString,
    disconnected: SharedString,
    forward: SharedString,
    reverse: SharedString,
    energy: SharedString,
    capacity: SharedString,
    signals: SharedString,
}

impl SidebarLabels {
    fn load(prefs: &Preferences) -> Self {
        Self {
            channels: LABELS.map(|key| prefs.t(key).into()),
            min: prefs.t("minimum").into(),
            avg: prefs.t("average").into(),
            max: prefs.t("maximum").into(),
            min_temp: prefs.t("minimumTemperature").into(),
            max_temp: prefs.t("maximumTemperature").into(),
            connected: prefs.t("connected").into(),
            disconnected: prefs.t("disconnected").into(),
            forward: prefs.t("forwardCurrent").into(),
            reverse: prefs.t("reverseCurrent").into(),
            energy: prefs.t("energy").into(),
            capacity: prefs.t("capacity").into(),
            signals: prefs.t("signals").into(),
        }
    }
}

struct SidebarState {
    skin: Skin,
    mono: SharedString,
    ui_font: SharedString,
    locale: &'static str,
    width: f32,
    window_height: f32,
    live: Values,
    stats: Summary<4>,
    sparks: Arc<[Sparkline; 4]>,
    signed_current: bool,
    temp_on: bool,
    scroll: ScrollHandle,
}

#[derive(Default)]
pub(super) struct SidebarView {
    key: Option<SidebarKey>,
    state: Option<SidebarState>,
    labels_locale: Option<&'static str>,
    labels: SidebarLabels,
}

impl SidebarView {
    fn matches(&self, key: &SidebarKey, mono: &SharedString, ui_font: &SharedString) -> bool {
        if self.key.as_ref() != Some(key) {
            return false;
        }
        let Some(state) = &self.state else {
            return false;
        };
        state.mono == *mono && state.ui_font == *ui_font
    }

    fn update(&mut self, key: SidebarKey, state: SidebarState, prefs: &Preferences) {
        if self.labels_locale != Some(state.locale) {
            self.labels = SidebarLabels::load(prefs);
            self.labels_locale = Some(state.locale);
        }
        self.key = Some(key);
        self.state = Some(state);
    }

    fn num(mono: &SharedString, text: impl Into<SharedString>) -> Div {
        div()
            .font_family(mono.clone())
            .font_features(tabular_features())
            .child(text.into())
    }

    fn reading(state: &SidebarState, labels: &SidebarLabels, i: usize, height: f32) -> Div {
        let s = state.skin;
        let live = state.live[i];
        let stats = state.stats.signals[i];
        let spark = state.sparks[i];
        let width = state.width;
        let accent = s.colors[i];
        let digits = if i == 3 { 1 } else { 4 };
        let signed = i == 1 && state.signed_current && live.is_finite();
        let stat_labels = if state.locale != "ja" && i == 3 {
            [&labels.min_temp, &labels.avg, &labels.max_temp]
        } else {
            [&labels.min, &labels.avg, &labels.max]
        };
        let compact = width < 224.;
        let short = height < 108.;
        let inline = height < 92.;

        // Calibrated precision range bar: uses 25% headroom on positive signals
        // so live readings move dynamically instead of pegging at 100%, with an
        // average tick mark showing live vs session mean at a glance.
        let (level, avg_pos) = if stats.count > 0 && live.is_finite() {
            let mean = stats.mean();
            if stats.min < 0. {
                let span = (stats.max - stats.min).max(1e-6);
                (
                    ((live - stats.min) / span).clamp(0., 1.) as f32,
                    Some(((mean - stats.min) / span).clamp(0., 1.) as f32),
                )
            } else {
                let cap = (stats.max.max(live) * 1.25).max(1e-6);
                (
                    (live / cap).clamp(0., 1.) as f32,
                    Some((mean / cap).clamp(0., 1.) as f32),
                )
            }
        } else {
            (0., None)
        };

        let title = row()
            .gap(s.p(6.))
            .min_w_0()
            .child(s.dot(accent))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(s.p(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(s.muted)
                    .child(labels.channels[i].clone()),
            )
            .child(spacer())
            .when(i == 3, |b| {
                let on = state.temp_on;
                b.child(s.dot(if on { s.live } else { s.faint }))
                    .when(!compact && !inline, |b| {
                        b.child(div().text_size(s.p(11.)).text_color(s.faint).child(if on {
                            labels.connected.clone()
                        } else {
                            labels.disconnected.clone()
                        }))
                    })
            })
            .when(signed, |b| {
                b.child(
                    s.icon(
                        if live < 0. {
                            "arrow-left"
                        } else {
                            "arrow-right"
                        },
                        13.,
                    )
                    .text_color(accent),
                )
                .when(!compact && !inline, |b| {
                    b.child(
                        div()
                            .text_size(s.p(11.))
                            .text_color(s.faint)
                            .child(if live < 0. {
                                labels.reverse.clone()
                            } else {
                                labels.forward.clone()
                            }),
                    )
                })
            });

        let number = value(live, digits);
        let available = if inline {
            width - if compact { 92. } else { 118. }
        } else {
            width - 52.
        };
        let font_size =
            (available / (number.chars().count().max(1) as f32 * 0.62)).min(if inline {
                19.
            } else if short {
                23.
            } else {
                26.
            });
        let unit_size: f32 = if inline { 12. } else { 14. };
        let unit_lift = ((font_size - unit_size) * 0.16).max(0.);
        let reading = div()
            .flex()
            .items_end()
            .flex_none()
            .gap(s.p(4.))
            .child(
                Self::num(&state.mono, number)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(s.p(font_size))
                    .line_height(s.p(font_size * 1.05))
                    .text_color(if live.is_finite() { s.ink } else { s.faint }),
            )
            .child(
                div()
                    .pb(s.p(unit_lift))
                    .text_size(s.p(unit_size))
                    .line_height(s.p(unit_size * 1.05))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(accent)
                    .child(UNITS[i]),
            );

        // Sleek calibrated precision level bar with average tick marker.
        let meter = div()
            .relative()
            .h(s.p(3.))
            .w_full()
            .flex_none()
            .rounded_full()
            .bg(s.bg)
            .child(
                div()
                    .h_full()
                    .w(relative(level))
                    .rounded_full()
                    .bg(accent.opacity(if s.dark { 0.85 } else { 0.80 })),
            )
            .when_some(avg_pos, |b, pos| {
                b.child(
                    div()
                        .absolute()
                        .left(relative(pos))
                        .top(s.p(-1.5))
                        .w(px(1.5))
                        .h(s.p(6.))
                        .rounded_full()
                        .bg(s.ink.opacity(0.55)),
                )
            });

        let stat_size = if compact { 10. } else { 10.5 };
        let mut strip = row()
            .w_full()
            .justify_between()
            .gap(s.p(4.))
            .text_size(s.p(stat_size));
        for (n, stat_val) in [stats.min, stats.mean(), stats.max].into_iter().enumerate() {
            strip = strip.child(
                row()
                    .flex_none()
                    .gap(s.p(3.))
                    .child(div().text_color(s.faint).child(stat_labels[n].clone()))
                    .child(
                        Self::num(&state.mono, value(stat_val, digits.min(3)))
                            .text_color(if stats.count > 0 { s.muted } else { s.faint }),
                    ),
            );
        }

        let show_spark = !inline && height >= 96.;
        let spark_h = if height >= 128. {
            24.
        } else if height >= 112. {
            19.
        } else {
            14.
        };

        // Crisp neutral framed card with zero GPU shadow overdraw.
        let card = col()
            .bg(s.panel)
            .border_1()
            .border_color(s.line)
            .rounded(s.p(7.))
            .overflow_hidden()
            .flex_none()
            .h(s.p(height))
            .justify_between()
            .px(s.p(if compact { 10. } else { 12. }))
            .py(s.p(if short { 6. } else { 8. }));
        let card = if inline {
            card.child(title.child(reading))
        } else {
            card.child(title).child(reading)
        };
        card.when(show_spark, |b| {
            b.child(
                div()
                    .w_full()
                    .h(s.p(spark_h))
                    .flex_none()
                    .child(paint_sparkline(spark, accent, s.line, s.dark, s.scale)),
            )
        })
        .child(meter)
        .child(strip)
    }
}

impl Render for SidebarView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = &self.state else {
            return col().id("readings").size_full();
        };
        let s = state.skin;
        let compact = state.window_height < 735.;
        let narrow = state.width < 224.;
        let gap = if compact { 6. } else { 8. };
        let bottom_h = if compact { 118. } else { 132. };
        let height = ((state.window_height - 134. - 4. * gap - bottom_h) / 4.).clamp(71., 158.);

        let mut side = col()
            .id("readings")
            .size_full()
            .gap(s.p(gap))
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .children((0..4).map(|i| Self::reading(state, &self.labels, i, height)));

        // Bottom Energy / Capacity / Signals card (no duplicate Duration row, no shadows).
        let mut energy = col()
            .bg(s.panel)
            .border_1()
            .border_color(s.line)
            .rounded(s.p(7.))
            .overflow_hidden()
            .gap(s.p(4.))
            .px(s.p(if narrow { 10. } else { 12. }))
            .py(s.p(if compact { 7. } else { 10. }))
            .flex_none();
        for (title, reading, unit) in [
            (
                self.labels.energy.clone(),
                value(state.stats.energy.wh, 4),
                "Wh",
            ),
            (
                self.labels.capacity.clone(),
                value(state.stats.energy.mah, 2),
                "mAh",
            ),
        ] {
            let val_size: f32 = if compact || narrow { 14. } else { 15.5 };
            let unit_size: f32 = 11.;
            let unit_lift = ((val_size - unit_size) * 0.16).max(0.);
            energy = energy.child(
                row()
                    .gap(s.p(6.))
                    .child(s.label(title).text_size(s.p(11.5)))
                    .child(spacer())
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(s.p(4.))
                            .child(
                                Self::num(&state.mono, reading)
                                    .text_size(s.p(val_size))
                                    .line_height(s.p(val_size * 1.1))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(s.ink),
                            )
                            .child(
                                div()
                                    .w(s.p(28.))
                                    .pb(s.p(unit_lift))
                                    .text_size(s.p(unit_size))
                                    .line_height(s.p(unit_size * 1.1))
                                    .text_color(s.muted)
                                    .child(unit),
                            ),
                    ),
            );
        }

        let mut signals = col()
            .mt(s.p(if compact { 2. } else { 4. }))
            .pt(s.p(if compact { 5. } else { 7. }))
            .border_t_1()
            .border_color(s.grid)
            .gap(s.p(if compact { 3. } else { 4. }))
            .flex_none()
            .child(
                s.section_label(self.labels.signals.clone())
                    .text_color(s.faint),
            );
        for pair in [4usize, 6usize] {
            signals = signals.child(row().gap(s.p(if narrow { 8. } else { 14. })).children(
                [pair, pair + 1].map(|channel| {
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap(s.p(4.))
                        .text_size(s.p(if narrow { 11. } else { 11.5 }))
                        .child(s.dot(s.colors[channel]))
                        .child(
                            div()
                                .font_family(state.mono.clone())
                                .text_color(s.muted)
                                .child(self.labels.channels[channel].clone()),
                        )
                        .child(spacer())
                        .child(
                            Self::num(&state.mono, value(state.live[channel], 2)).text_color(
                                if state.live[channel].is_finite() {
                                    s.ink
                                } else {
                                    s.faint
                                },
                            ),
                        )
                        .child(div().text_size(s.p(10.5)).text_color(s.faint).child("V"))
                }),
            ));
        }

        side = side.child(energy.child(signals));
        side
    }
}

pub(super) const RATES: [(u64, &str); 8] = [
    (1, "rate1000"),
    (10, "rate100"),
    (100, "rate10"),
    (250, "rate4"),
    (500, "rate2"),
    (1000, "rate1"),
    (5000, "rate02"),
    (10000, "rate01"),
];

fn value(v: f64, digits: usize) -> SharedString {
    if !v.is_finite() {
        return SharedString::new_static("—");
    }
    if v.abs() >= 10000. {
        return format!("{v:.2e}").into();
    }
    format!("{v:.digits$}").into()
}

fn paint_sparkline(
    spark: Sparkline,
    accent: Hsla,
    baseline_color: Hsla,
    dark: bool,
    scale: f32,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 2. || h <= 2. {
                return;
            }
            let pad_y = 1.5 * scale;
            let usable_h = (h - pad_y * 2.).max(1.);
            let line_h = px(1. / window.scale_factor());

            if spark.count < 2 {
                // Quiet baseline hair when no waveform data yet.
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left(), bounds.bottom() - px(pad_y) - line_h),
                        size(bounds.size.width, line_h),
                    ),
                    baseline_color,
                ));
                return;
            }

            let zero_y = bounds.bottom() - px(pad_y + spark.zero * usable_h);
            // Subtle translucent zero-line reference when signed trace crosses zero.
            if spark.zero > 0.05 && spark.zero < 0.95 {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left(), zero_y),
                        size(bounds.size.width, line_h),
                    ),
                    baseline_color,
                ));
            }

            // Pure `paint_quad` 48-column micro-waveform: zero `PathBuilder`,
            // zero `lyon`/`tiny_skia` tessellation, zero D3D11 path pipeline.
            let cols = spark.count as f32;
            let cap_h = px(1.5 * scale);
            let riser_w = px(1.25 * scale);
            let fill_color = accent.opacity(if dark { 0.16 } else { 0.11 });
            let stroke_color = accent.opacity(if dark { 0.92 } else { 0.88 });
            let mut prev_y: Option<Pixels> = None;

            for (k, &norm) in spark.samples[..spark.count].iter().enumerate() {
                if !norm.is_finite() {
                    prev_y = None;
                    continue;
                }
                let x0 = bounds.left() + px((k as f32 * w / cols).floor());
                let x1 = bounds.left() + px((((k + 1) as f32) * w / cols).floor());
                let col_w = (x1 - x0).max(px(1.));
                let y = bounds.bottom() - px(pad_y + norm * usable_h);

                if y <= zero_y {
                    let body_top = y + cap_h;
                    if zero_y > body_top {
                        window.paint_quad(fill(
                            Bounds::new(point(x0, body_top), size(col_w, zero_y - body_top)),
                            fill_color,
                        ));
                    }
                    window.paint_quad(fill(
                        Bounds::new(point(x0, y), size(col_w, cap_h)),
                        stroke_color,
                    ));
                } else {
                    let cap_top = (y - cap_h).max(zero_y);
                    if cap_top > zero_y {
                        window.paint_quad(fill(
                            Bounds::new(point(x0, zero_y), size(col_w, cap_top - zero_y)),
                            fill_color,
                        ));
                    }
                    window.paint_quad(fill(
                        Bounds::new(point(x0, cap_top), size(col_w, (y - cap_top).max(cap_h))),
                        stroke_color,
                    ));
                }

                if let Some(py) = prev_y {
                    let top = y.min(py);
                    let bot = y.max(py);
                    if bot - top > cap_h {
                        window.paint_quad(fill(
                            Bounds::new(point(x0, top), size(riser_w, bot - top)),
                            stroke_color,
                        ));
                    }
                }
                prev_y = Some(y);
            }
        },
    )
    .size_full()
}

impl Desktop {
    pub(super) fn record_button(&self, pd: bool, cx: &Context<Self>) -> Stateful<Div> {
        let key = if self.recording {
            "pauseRecording"
        } else if !pd && !self.data.is_empty() {
            "continueRecording"
        } else {
            "startRecording"
        };
        let kind = if self.recording {
            Kind::Danger
        } else {
            Kind::Primary
        };
        let available = self.connection.connected()
            && !self.connection.busy
            && (!self.files.importing || self.recording);
        self.skin
            .button(
                "record",
                if self.recording { "pause" } else { "record" },
                if self.size.width < if pd { 1040. } else { 690. } {
                    String::new()
                } else {
                    self.t(key)
                },
                enabled(available, kind),
            )
            .font_weight(FontWeight::SEMIBOLD)
            .when(!available, |b| b.bg(self.skin.hover))
            .tooltip(tip(self.t(if self.connection.connected() {
                key
            } else {
                "pleaseConnect"
            })))
            .when(available, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.toggle_record(cx)))
            })
    }

    fn rate_menu(&mut self, anchor: Bounds<Pixels>, cx: &mut Context<Self>) {
        let selected = RATES.iter().position(|&(ms, _)| ms == self.prefs.rate());
        let items = RATES.map(|(ms, key)| OptionRow {
            label: self.t(key),
            detail: if ms < 1000 {
                format!("{ms} ms")
            } else {
                format!("{} s", ms / 1000)
            },
            icon: "",
            enabled: ms >= 10 || self.connection.high_rate(),
            swatch: None,
        });
        self.show_menu("rate", anchor, items, selected, cx, |this, i, cx| {
            let interval = RATES[i].0;
            if interval != this.prefs.rate() {
                this.change_rate(interval, cx);
            }
        });
    }

    fn commands(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let compact = self.size.width
            < match self.prefs.locale {
                "en" => 1240.,
                "ja" => 1220.,
                _ => 1040.,
            };
        let mini = self.size.width < 780.;
        let tiny = self.size.width < 515.;
        let rate = shell::frequency(self.prefs.rate());
        let ready = !self.files.busy && !self.files.importing;
        let data = ready && !self.data.is_empty();
        let import = ready && !self.connection.busy;
        let can_reset = !self.recording && import;
        let label = |key| if compact { String::new() } else { self.t(key) };
        let auto = self.prefs.values["autoPause"]["enabled"] == true;
        let configure_pause = !auto && self.prefs.values["autoPause"]["basis"] == "none";
        let temp = self.connection.temp_on;
        let report = self.data.len() > 1 || self.reports.running();
        let active_wash = if s.dark { s.surface } else { s.hover };
        let split_action = |button: Stateful<Div>, key: &'static str, panel: Panel| {
            let open = self.panel == Some(panel);
            row()
                .flex_none()
                .rounded(s.p(5.))
                .when(open, |b| b.bg(active_wash))
                .child(button.pr(s.p(if tiny { 3. } else { 6. })))
                .child(
                    s.button(key, "", "", Kind::Flat)
                        .px(s.p(if tiny { 2. } else { 4. }))
                        .child(s.chevron(open))
                        .tooltip(tip(self.t(key)))
                        .flyout(panel, cx),
                )
        };
        let split_chip = |chip: Stateful<Div>, key: &'static str, panel: Panel, on: bool| {
            let open = self.panel == Some(panel);
            let lit = on || open;
            row()
                .flex_none()
                .h(s.p(26.))
                .rounded(s.p(5.))
                .overflow_hidden()
                .bg(if lit {
                    active_wash
                } else {
                    transparent_black()
                })
                .child(
                    chip.h_full()
                        .rounded_none()
                        .bg(transparent_black())
                        .px(s.p(if tiny { 5. } else { 7. })),
                )
                .when(lit, |b| b.child(div().w(px(1.)).h(s.p(12.)).bg(s.line)))
                .child(
                    row()
                        .id(key)
                        .flex_none()
                        .h_full()
                        .px(s.p(if tiny { 3. } else { 5. }))
                        .border_1()
                        .border_color(transparent_black())
                        .cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(move |b| b.border_color(s.hot))
                        .hover(move |b| b.bg(s.hover))
                        .active(|b| b.opacity(0.78))
                        .child(s.chevron(open))
                        .tooltip(tip(self.t(key)))
                        .flyout(panel, cx),
                )
        };
        s.toolbar()
            .id("record-bar")
            .overflow_x_scroll()
            .gap(s.p(if mini { 2. } else { 4. }))
            .when(tiny, |b| b.px(s.p(5.)))
            .child(self.record_button(false, cx))
            .when(!compact, |b| {
                b.child(s.label(self.t("sampleRate")).ml(s.p(6.)))
            })
            .child(
                self.select_button("rate", rate, !self.connection.busy)
                    .min_w(s.p(if mini { 70. } else { 88. }))
                    .when(tiny, |b| b.px(s.p(6.)).gap(s.p(5.)))
                    .tooltip(tip(self.t("sampleRate")))
                    .when(!self.connection.busy, |b| b.on_popup(cx, Self::rate_menu)),
            )
            .when(!tiny, |b| b.child(s.rule()))
            .child(split_action(
                s.button(
                    "csv-out",
                    "arrow-export",
                    if mini {
                        String::new()
                    } else {
                        self.t("exportCsv")
                    },
                    enabled(data, Kind::Flat),
                )
                .tooltip(tip(self.t("exportCsv")))
                .when(data, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.export_data(false, false, cx)))
                }),
                "exportOptions",
                Panel::Csv,
            ))
            .child(
                s.button(
                    "report",
                    "list",
                    label("videoExport"),
                    enabled(report, Kind::Flat),
                )
                .tooltip(tip(self.t("videoExport")))
                .when(report, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.open_report(cx)))
                }),
            )
            .child(
                s.button(
                    "csv-in",
                    "arrow-download",
                    if mini {
                        String::new()
                    } else {
                        self.t("importCsv")
                    },
                    enabled(import, Kind::Flat),
                )
                .tooltip(tip(self.t("importCsv")))
                .when(import, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.pick_import(false, cx)))
                }),
            )
            .child(
                s.button(
                    "reset",
                    "delete",
                    label("reset"),
                    enabled(can_reset, Kind::Flat),
                )
                .tooltip(tip(self.t("clearChart")))
                .when(can_reset, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.request_clear(false, cx)))
                }),
            )
            .child(spacer())
            .child(
                s.button(
                    "display",
                    "eye",
                    label("display"),
                    if self.panel == Some(Panel::Display) {
                        Kind::Selected
                    } else {
                        Kind::Flat
                    },
                )
                .h(s.p(26.))
                .child(s.chevron(self.panel == Some(Panel::Display)))
                .tooltip(tip(self.t("display")))
                .flyout(Panel::Display, cx),
            )
            .child(split_chip(
                s.toggle_chip("auto", "pause", label("autoPause"), auto)
                    .tooltip(tip(self.t("autoPause")))
                    .when(configure_pause, |b| b.flyout(Panel::AutoPause, cx))
                    .when(!configure_pause, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.prefs.values["autoPause"]["enabled"] = (!auto).into();
                            this.save(cx);
                        }))
                    }),
                "autoPauseSettings",
                Panel::AutoPause,
                auto,
            ))
            .child(split_chip(
                s.toggle_chip_when(
                    "temp",
                    "thermometer",
                    label("temperatureService"),
                    temp,
                    !self.connection.temp_busy,
                )
                .tooltip(tip(self.t("temperatureService")))
                .when(!self.connection.temp_busy, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.toggle_temp(cx)))
                }),
                "temperatureSettings",
                Panel::Temperature,
                temp && !self.connection.temp_busy,
            ))
    }

    pub(super) fn readings(&self) -> Values {
        let stored = self
            .data
            .len()
            .checked_sub(1)
            .map(|i| self.data.at(i).values)
            .unwrap_or([f64::NAN; 8]);
        self.live.unwrap_or(stored)
    }

    fn sidebar_host(&self, width: f32, sparks: Arc<[Sparkline; 4]>, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let stats = self
            .chart
            .summary
            .as_ref()
            .map(|(_, s)| *s)
            .unwrap_or_else(|| self.data.summary.readings());
        let live = self.readings();
        let key = SidebarKey::of(self, width, live, stats, &sparks);
        let mono = self.mono();
        let ui_font = self.ui_font();
        let host = div().h_full().w(s.p(width)).flex_none();
        if self.sidebar_view.read(cx).matches(&key, &mono, &ui_font) {
            host.child(
                AnyView::from(self.sidebar_view.clone())
                    .cached(StyleRefinement::default().size_full()),
            )
        } else {
            let state = SidebarState {
                skin: s,
                mono,
                ui_font,
                locale: self.prefs.locale,
                width,
                window_height: self.size.height,
                live,
                stats,
                sparks,
                signed_current: self.prefs.flag("signedCurrent"),
                temp_on: self.connection.temp_on,
                scroll: self.chart.readings_scroll.clone(),
            };
            self.sidebar_view
                .update(cx, |view, _| view.update(key, state, &self.prefs));
            host.child(self.sidebar_view.clone())
        }
    }

    fn legend(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let visible = self.prefs.channels();
        let narrow = self.size.width < 1020.;
        let tiny = self.size.width < 690.;
        let can_mark = self.recording || !self.data.is_empty();
        let has_marks = !self.data.markers.is_empty();

        // Display-only borderless legend matching 6551328 (zero hover/click churn).
        let items = (0..8).filter(|&i| visible[i]).map(|i| {
            let label = if narrow && i < 4 {
                UNITS[i].to_owned()
            } else {
                self.t(LABELS[i])
            };
            row()
                .flex_none()
                .when(tiny, |b| b.min_w(s.p(38.)).justify_center())
                .gap(s.p(if tiny { 4. } else { 6. }))
                .child(
                    div()
                        .flex_none()
                        .w(s.p(if tiny { 6. } else { 8. }))
                        .h(s.p(2.))
                        .rounded_full()
                        .bg(s.colors[i]),
                )
                .child(
                    div()
                        .text_size(s.p(if tiny { 10.5 } else { 12. }))
                        .text_color(s.muted)
                        .child(label),
                )
        });

        row()
            .flex_none()
            .gap(s.p(if tiny { 4. } else { 8. }))
            .min_h(s.p(if tiny { 30. } else { 36. }))
            .px(s.p(if tiny { 6. } else { 14. }))
            .py(s.p(4.))
            .bg(s.panel)
            .child(
                row()
                    .flex_wrap()
                    .min_w_0()
                    .gap(s.p(if tiny {
                        6.
                    } else if narrow {
                        10.
                    } else {
                        16.
                    }))
                    .children(items),
            )
            .child(spacer())
            .child(
                row()
                    .flex_none()
                    .rounded(s.p(5.))
                    .when(self.panel == Some(Panel::Markers), |b| {
                        b.bg(if s.dark { s.surface } else { s.hover })
                    })
                    .child(
                        s.button(
                            "mark",
                            "flag",
                            if narrow {
                                String::new()
                            } else {
                                self.t("addMarker")
                            },
                            enabled(can_mark, Kind::Flat),
                        )
                        .h(s.p(24.))
                        .tooltip(tip(self.t("addMarkerHint")))
                        .when(can_mark, |b| {
                            b.on_click(cx.listener(|this, _, _, cx| this.add_marker(None, cx)))
                        }),
                    )
                    .child(
                        s.button("marker-list", "", "", enabled(has_marks, Kind::Flat))
                            .h(s.p(24.))
                            .child(s.chevron(self.panel == Some(Panel::Markers)))
                            .px(s.p(4.))
                            .tooltip(tip(self.t("markerList")))
                            .when(has_marks, |b| b.flyout(Panel::Markers, cx)),
                    ),
            )
    }

    pub(super) fn monitor(&self, scale: f32, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let data = self.chart.snapshot(&self.data);
        let sparks = self.chart.sparklines(&self.data, self.recording);
        let plot = self.plot(false, data.clone(), scale, cx);
        let width = (self.prefs.number("realtimePanelWidth") as f32)
            .clamp(200., 360.)
            .min((self.size.width * 0.38).max(180.));
        let (left, right) = self.chart.range(&self.data);
        let points = self.data.window(left, right).len();
        let wall = self.prefs.flag("useSystemTime");
        let caption = if self.chart.computing {
            self.t("calculatingRange")
        } else {
            self.t("durationPoints")
                .replace(
                    "{duration}",
                    &duration(if points == 0 { 0. } else { right - left }),
                )
                .replace("{points}", &points.to_string())
        };
        let short = self.size.height < 390.;
        let timeline = col()
            .px(s.p(14.))
            .pt(s.p(if short { 3. } else { 8. }))
            .pb(s.p(if short { 5. } else { 10. }))
            .gap(s.p(6.))
            .border_t_1()
            .border_color(s.grid)
            .flex_none()
            .when(!short, |b| {
                b.child(
                    row()
                        .justify_between()
                        .text_color(s.muted)
                        .text_size(s.p(11.5))
                        .child(self.num(time_label(&self.data, left, wall)))
                        .when(self.size.width > 770., |b| {
                            b.child(s.label(caption).text_size(s.p(11.5)))
                        })
                        .child(self.num(time_label(
                            &self.data,
                            if self.data.is_empty() { 0. } else { right },
                            wall,
                        ))),
                )
            })
            .child(self.plot(true, data, scale, cx));
        col().min_h_0().flex_1().child(self.commands(cx)).child(
            div()
                .flex()
                .min_h_0()
                .flex_1()
                .p(s.p(if short { 5. } else { 8. }))
                .child(self.sidebar_host(width, sparks, cx))
                .child(s.scrollbar(&self.chart.readings_scroll, cx))
                .child(
                    row()
                        .id("readings-drag")
                        .justify_center()
                        .flex_none()
                        .w(s.p(if short { 6. } else { 12. }))
                        .h_full()
                        .cursor(CursorStyle::ResizeColumn)
                        .tooltip(tip(self.t("adjustReadings")))
                        .group("resize-readings")
                        .child(
                            div()
                                .w(s.p(3.))
                                .h(s.p(34.))
                                .rounded_full()
                                .bg(s.faint.opacity(0.45))
                                .group_hover("resize-readings", move |b| b.bg(s.hot)),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, _, _| {
                                this.resize_readings(e.position.x, width)
                            }),
                        ),
                )
                .child(
                    col()
                        .bg(s.panel)
                        .border_1()
                        .border_color(s.line)
                        .rounded(s.p(7.))
                        .overflow_hidden()
                        .flex_1()
                        .min_w_0()
                        .child(self.legend(cx))
                        .child(s.hairline_h())
                        .child(plot)
                        .child(timeline),
                ),
        )
    }

    pub(super) fn add_marker(&mut self, cursor: Option<usize>, cx: &mut Context<Self>) {
        if self.files.importing || self.closing {
            return;
        }
        // A live button marks the next incoming sample. Resolve its row now,
        // independent of frame throttling and time spent editing the label.
        let state = self.feed.capture.lock().unwrap();
        let index = if let Some(row) = cursor.filter(|&row| row < state.data.len()) {
            row
        } else if state.recording() {
            state.data.len()
        } else if let Some(last) = state.data.len().checked_sub(1) {
            last
        } else {
            return;
        };
        let number = state.data.markers.len() + 1;
        drop(state);
        let label = self
            .t("markerDefaultLabel")
            .replace("{n}", &number.to_string());
        if self.prefs.flag("immediateMarker") {
            self.save_marker(index, &label, true, cx);
        } else {
            self.chart.pending_label = Some(label);
            self.open(Panel::Marker(index, true), cx);
        }
    }

    pub(super) fn save_marker(
        &mut self,
        index: usize,
        label: &str,
        add: bool,
        cx: &mut Context<Self>,
    ) {
        let mut state = self.feed.capture.lock().unwrap();
        let label = files::marker(label);
        if label.is_empty() {
            if !add {
                state.data.markers_mut().remove(&index);
            }
        } else {
            let label = if add {
                if let Some(previous) = state.data.markers.get(&index) {
                    files::marker(&format!("{previous} / {label}"))
                } else {
                    label
                }
            } else {
                label
            };
            state.data.markers_mut().insert(index, label);
        }
        drop(state);
        self.refresh_snapshot(cx);
        self.rewrite_recovery(cx);
    }
}
