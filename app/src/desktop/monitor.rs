// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::recording::Stats;
use shell::{duration, time_label, tip};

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

fn value(v: f64, digits: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    if v.abs() >= 10000. {
        return format!("{v:.2e}");
    }
    format!("{v:.digits$}")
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
                if self.size.width < 690. {
                    String::new()
                } else {
                    self.t(key)
                },
                enabled(available, kind),
            )
            .tooltip(tip(self.t(if self.connection.connected() {
                key
            } else {
                "pleaseConnect"
            })))
            .when(available, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.toggle_record(cx)))
            })
    }

    fn commands(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let compact = self.size.width
            < match self.prefs.locale {
                "en" => 1250.,
                "ja" => 1210.,
                _ => 1070.,
            };
        let mini = self.size.width < 790.;
        let rate = shell::frequency(self.prefs.rate());
        let data = !self.data.is_empty() && !self.files.busy;
        let can_reset = !self.recording && !self.connection.busy && !self.files.importing;
        let label = |key| if compact { String::new() } else { self.t(key) };
        let auto = self.prefs.values["autoPause"]["enabled"] == true;
        let temp = self.connection.temp_on;
        let report = self.data.len() > 1 || self.reports.running();
        let arrow = |key, panel| {
            s.button(key, "chevron-down", "", Kind::Flat)
                .px(s.p(2.))
                .tooltip(tip(self.t(key)))
                .on_click(cx.listener(move |this, _, _, cx| this.open(panel, cx)))
        };
        s.toolbar()
            .id("record-bar")
            .overflow_x_scroll()
            .gap(s.p(if mini { 1. } else { 4. }))
            .child(self.record_button(false, cx))
            .when(!compact, |b| {
                b.child(s.label(self.t("sampleRate")).ml(s.p(6.)))
            })
            .child(
                s.button("rate", "", rate, Kind::Plain)
                    .child(s.icon("chevron-down", 12.))
                    .tooltip(tip(self.t("sampleRate")))
                    .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Rate, cx))),
            )
            .child(s.rule())
            .child(
                row()
                    .child(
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
                            b.on_click(
                                cx.listener(|this, _, _, cx| this.export_data(false, false, cx)),
                            )
                        }),
                    )
                    .child(arrow("exportOptions", Panel::Csv)),
            )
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
                    enabled(!self.files.importing, Kind::Flat),
                )
                .tooltip(tip(self.t("importCsv")))
                .on_click(cx.listener(|this, _, _, cx| this.pick_import(false, cx))),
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
                s.button("display", "eye", label("display"), Kind::Flat)
                    .tooltip(tip(self.t("display")))
                    .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Display, cx))),
            )
            .child(
                row()
                    .child(
                        s.button("auto", "pause", label("autoPause"), active(auto))
                            .tooltip(tip(self.t("autoPause")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !auto && this.prefs.values["autoPause"]["basis"] == "none" {
                                    this.open(Panel::AutoPause, cx);
                                } else {
                                    this.prefs.values["autoPause"]["enabled"] = (!auto).into();
                                    this.save(cx);
                                }
                            })),
                    )
                    .child(arrow("autoPauseSettings", Panel::AutoPause)),
            )
            .child(
                row()
                    .child(
                        s.button(
                            "temp",
                            "fire",
                            label("temperatureService"),
                            enabled(!self.connection.temp_busy, active(temp)),
                        )
                        .tooltip(tip(self.t("temperatureService")))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_temp(cx))),
                    )
                    .child(arrow("temperatureSettings", Panel::Temperature)),
            )
    }

    fn reading(&self, i: usize, live: f64, stats: Stats, height: f32) -> Div {
        let s = self.skin;
        let accent = s.colors[i];
        let digits = if i == 3 { 1 } else { 4 };
        let signed = i == 1 && self.prefs.flag("signedCurrent") && live.is_finite();
        let limits = if i == 3 {
            ["minimumTemperature", "average", "maximumTemperature"]
        } else {
            ["minimum", "average", "maximum"]
        };
        let labels = if self.prefs.locale == "ja" && i == 3 {
            ["minimum", "average", "maximum"]
        } else {
            limits
        };
        let cap = if stats.count > 0 {
            stats.max.abs().max(stats.min.abs())
        } else {
            0.
        };
        let fraction = if cap > 0. && live.is_finite() {
            (live.abs() / cap).min(1.) as f32
        } else {
            0.
        };
        let mut metric = col()
            .flex_none()
            .h(s.p(height))
            .justify_between()
            .px(s.p(15.))
            .py(s.p(9.))
            .border_b_1()
            .border_color(s.line)
            .child(
                row()
                    .gap(s.p(7.))
                    .child(div().bg(accent).w(s.p(3.)).h(s.p(12.)))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.t(LABELS[i])),
                    )
                    .child(spacer())
                    .when(i == 3, |b| {
                        b.child(s.label(self.t(if self.connection.temp_on {
                            "connected"
                        } else {
                            "disconnected"
                        })))
                    })
                    .when(signed, |b| {
                        b.child(s.label(self.t(if live < 0. {
                            "reverseCurrent"
                        } else {
                            "forwardCurrent"
                        })))
                    }),
            )
            .child(
                row()
                    .justify_end()
                    .gap(s.p(10.))
                    .when(signed, |b| {
                        b.child(
                            s.icon(
                                if live < 0. {
                                    "arrow-left"
                                } else {
                                    "arrow-right"
                                },
                                17.,
                            )
                            .text_color(accent),
                        )
                    })
                    .child(
                        div()
                            .font_family(self.mono())
                            .text_size(s.p(if height < 106. { 26. } else { 31. }))
                            .line_height(s.p(32.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if live.is_finite() { s.text } else { s.muted })
                            .child(value(live, digits)),
                    )
                    .child(
                        div()
                            .w(s.p(22.))
                            .text_size(s.p(15.))
                            .text_color(accent)
                            .child(UNITS[i]),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        // The level meter is a single layout node even on a live feed.
                        let step = (bounds.size.width + s.p(2.)) / 32.;
                        let tick_size = size((step - s.p(2.)).max(px(1.)), bounds.size.height);
                        for tick in 0..32 {
                            let origin = point(bounds.left() + step * tick as f32, bounds.top());
                            let color = if (tick as f32) < fraction * 32. {
                                accent
                            } else {
                                s.line
                            };
                            window.paint_quad(fill(Bounds::new(origin, tick_size), color));
                        }
                    },
                )
                .w_full()
                .h(s.p(3.))
                .flex_none(),
            );
        let mut strip = row().w_full().justify_between().text_size(s.p(12.));
        for (n, reading) in [stats.min, stats.mean(), stats.max].into_iter().enumerate() {
            strip = strip.child(
                col()
                    .when(n == 1, |b| b.items_center())
                    .when(n == 2, |b| b.items_end())
                    .child(s.label(self.t(labels[n])).text_size(s.p(10.5)))
                    .child(
                        div()
                            .font_family(self.mono())
                            .child(value(reading, digits.min(3))),
                    ),
            );
        }
        metric = metric.child(strip);
        metric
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

    fn sidebar(&self, width: f32) -> Stateful<Div> {
        let s = self.skin;
        let stats = self
            .chart
            .summary
            .as_ref()
            .map(|(_, s)| *s)
            .unwrap_or_else(|| self.data.summary.readings());
        let live = self.readings();
        let height = ((self.size.height - 304.) / 4.).clamp(103., 139.);
        let mut side = col()
            .id("readings")
            .h_full()
            .w(s.p(width))
            .flex_none()
            .overflow_y_scroll()
            .bg(s.panel)
            .children((0..4).map(|i| self.reading(i, live[i], stats.signals[i], height)));
        let mut energy = col()
            .gap(s.p(5.))
            .px(s.p(15.))
            .py(s.p(10.))
            .flex_none()
            .border_b_1()
            .border_color(s.line);
        for (key, reading, unit) in [
            ("energy", value(stats.energy.wh, 4), "Wh"),
            ("capacity", value(stats.energy.mah, 2), "mAh"),
        ] {
            energy = energy.child(
                row()
                    .gap(s.p(7.))
                    .child(s.label(self.t(key)))
                    .child(spacer())
                    .child(
                        div()
                            .font_family(self.mono())
                            .text_size(s.p(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(reading),
                    )
                    .child(s.label(unit).flex_none().whitespace_nowrap().w(s.p(32.))),
            );
        }
        side = side.child(energy);
        let mut signals = col()
            .px(s.p(15.))
            .py(s.p(9.))
            .gap(s.p(6.))
            .flex_none()
            .child(s.label(self.t("signals")));
        for i in [4, 6] {
            signals = signals.child(row().gap(s.p(14.)).children([i, i + 1].map(|channel| {
                row()
                    .flex_1()
                    .gap(s.p(3.))
                    .font_family(self.mono())
                    .child(
                        div()
                            .text_color(s.colors[channel])
                            .child(self.t(LABELS[channel])),
                    )
                    .child(spacer())
                    .child(value(live[channel], 2))
                    .child(s.label("V"))
            })));
        }
        side.child(signals)
    }

    fn legend(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let visible = self.prefs.channels();
        let narrow = self.size.width < 1020.;
        let tiny = self.size.width < 690.;
        let can_mark = self.recording || !self.data.is_empty();
        let has_marks = !self.data.markers.is_empty();
        let items = (0..8).filter(|&i| visible[i]).map(|i| {
            row()
                .flex_none()
                .when(tiny, |b| b.min_w(s.p(40.)).justify_center())
                .gap(s.p(if tiny { 3. } else { 6. }))
                .child(
                    div()
                        .w(s.p(if tiny { 8. } else { 15. }))
                        .h(s.p(3.))
                        .bg(s.colors[i]),
                )
                .child(if narrow && i < 4 {
                    UNITS[i].to_owned()
                } else {
                    self.t(LABELS[i])
                })
        });
        row()
            .flex_none()
            .gap(s.p(if tiny { 3. } else { 8. }))
            .min_h(s.p(if tiny { 37. } else { 45. }))
            .px(s.p(if tiny { 4. } else { 12. }))
            .border_b_1()
            .border_color(s.line)
            .child(spacer())
            .child(
                row()
                    .flex_wrap()
                    .min_w_0()
                    .justify_center()
                    .when(tiny, |b| b.text_size(s.p(10.5)))
                    .gap(s.p(if tiny {
                        4.
                    } else if narrow {
                        10.
                    } else {
                        19.
                    }))
                    .children(items),
            )
            .child(spacer())
            .child(
                row()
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
                        .tooltip(tip(self.t("addMarkerHint")))
                        .when(can_mark, |b| {
                            b.on_click(cx.listener(|this, _, _, cx| this.add_marker(None, cx)))
                        }),
                    )
                    .child(
                        s.button(
                            "marker-list",
                            "chevron-down",
                            "",
                            enabled(has_marks, Kind::Flat),
                        )
                        .px(s.p(3.))
                        .tooltip(tip(self.t("markerList")))
                        .when(has_marks, |b| {
                            b.on_click(cx.listener(|this, _, _, cx| this.open(Panel::Markers, cx)))
                        }),
                    ),
            )
    }

    pub(super) fn monitor(&self, scale: f32, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let data = Arc::new(self.data.clone());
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
            .px(s.p(12.))
            .pb(s.p(if short { 5. } else { 12. }))
            .gap(s.p(7.))
            .flex_none()
            .when(!short, |b| {
                b.child(
                    row()
                        .justify_between()
                        .font_family(self.mono())
                        .text_color(s.muted)
                        .text_size(s.p(12.))
                        .child(time_label(&self.data, left, wall))
                        .when(self.size.width > 770., |b| {
                            b.child(s.label(caption).font_family(self.ui_font()))
                        })
                        .child(time_label(
                            &self.data,
                            if self.data.is_empty() { 0. } else { right },
                            wall,
                        )),
                )
            })
            .child(self.plot(true, data, scale, cx));
        col().min_h_0().flex_1().child(self.commands(cx)).child(
            div()
                .flex()
                .min_h_0()
                .flex_1()
                .child(self.sidebar(width))
                .child(
                    div()
                        .id("readings-drag")
                        .flex_none()
                        .w(s.p(5.))
                        .h_full()
                        .bg(s.bg)
                        .cursor(CursorStyle::ResizeColumn)
                        .tooltip(tip(self.t("adjustReadings")))
                        .hover(move |b| b.bg(s.hot))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| this.resize_readings()),
                        ),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .bg(s.raised)
                        .child(self.legend(cx))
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
