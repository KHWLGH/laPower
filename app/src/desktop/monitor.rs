// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::recording::Stats;
use menu::OptionRow;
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
        let split = |button: Stateful<Div>, key, panel, on: bool| {
            let open = self.panel == Some(panel);
            row()
                .flex_none()
                .rounded(s.p(7.))
                .when(on || open, |b| b.bg(s.tint))
                .child(button.pr(s.p(if tiny { 3. } else { 6. })))
                .child(div().w(px(1.)).h(s.p(15.)).bg(if on || open {
                    s.hot.opacity(0.28)
                } else {
                    s.line
                }))
                .child(
                    s.button(key, "", "", active(open || on))
                        .px(s.p(if tiny { 2. } else { 5. }))
                        .child(s.chevron(open))
                        .tooltip(tip(self.t(key)))
                        .flyout(panel, cx),
                )
        };
        s.toolbar()
            .id("record-bar")
            .overflow_x_scroll()
            .gap(s.p(if mini { 1. } else { 4. }))
            .when(tiny, |b| b.px(s.p(5.)))
            .child(self.record_button(false, cx))
            .when(!compact, |b| {
                b.child(s.label(self.t("sampleRate")).ml(s.p(6.)))
            })
            .child(
                self.select_button("rate", rate, !self.connection.busy)
                    .min_w(s.p(if mini { 70. } else { 90. }))
                    .when(tiny, |b| b.px(s.p(6.)).gap(s.p(5.)))
                    .tooltip(tip(self.t("sampleRate")))
                    .when(!self.connection.busy, |b| b.on_popup(cx, Self::rate_menu)),
            )
            .when(!tiny, |b| b.child(s.rule()))
            .child(split(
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
                false,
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
                    active(self.panel == Some(Panel::Display)),
                )
                .child(s.chevron(self.panel == Some(Panel::Display)))
                .tooltip(tip(self.t("display")))
                .flyout(Panel::Display, cx),
            )
            .child(split(
                s.button("auto", "pause", label("autoPause"), active(auto))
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
            .child(split(
                s.button(
                    "temp",
                    "fire",
                    label("temperatureService"),
                    enabled(!self.connection.temp_busy, active(temp)),
                )
                .tooltip(tip(self.t("temperatureService")))
                .when(!self.connection.temp_busy, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.toggle_temp(cx)))
                }),
                "temperatureSettings",
                Panel::Temperature,
                temp,
            ))
    }

    fn reading(&self, i: usize, live: f64, stats: Stats, height: f32, width: f32) -> Div {
        let s = self.skin;
        let accent = s.colors[i];
        let digits = if i == 3 { 1 } else { 4 };
        let signed = i == 1 && self.prefs.flag("signedCurrent") && live.is_finite();
        let labels = if self.prefs.locale != "ja" && i == 3 {
            ["minimumTemperature", "average", "maximumTemperature"]
        } else {
            ["minimum", "average", "maximum"]
        };
        let cap = stats.max.abs().max(stats.min.abs());
        let level = if stats.count > 0 && cap > 0. && live.is_finite() {
            (live.abs() / cap).min(1.) as f32
        } else {
            0.
        };
        let compact = width < 225.;
        let short = height < 110.;
        let inline = height < 99.;
        let icon = ["flash", "heart-pulse", "plug-connected", "fire"][i];
        let title = row()
            .gap(s.p(if inline { 4. } else { 6. }))
            .when(!inline || !compact, |b| {
                b.child(
                    row()
                        .flex_none()
                        .justify_center()
                        .size(s.p(if short { 20. } else { 23. }))
                        .rounded(s.p(7.))
                        .bg(accent.opacity(0.11))
                        .child(s.icon(icon, 16.).text_color(accent)),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(inline && compact, |b| {
                        b.text_color(accent).text_size(s.p(12.))
                    })
                    .child(self.t(LABELS[i])),
            )
            .child(spacer())
            .when(i == 3, |b| {
                let on = self.connection.temp_on;
                b.child(s.dot(if on { s.good } else { s.faint }))
                    .when(!compact && !inline, |b| {
                        b.child(s.label(self.t(if on { "connected" } else { "disconnected" })))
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
                        16.,
                    )
                    .text_color(accent),
                )
                .when(!compact && !inline, |b| {
                    b.child(s.label(self.t(if live < 0. {
                        "reverseCurrent"
                    } else {
                        "forwardCurrent"
                    })))
                })
            });
        let number = value(live, digits);
        let available = if inline {
            width - if compact { 98. } else { 130. }
        } else {
            width - 62.
        };
        let font_size = (available / (number.chars().count() as f32 * 0.62)).min(if inline {
            20.
        } else if short {
            24.
        } else {
            29.
        });
        let reading = row()
            .flex_none()
            .gap(s.p(if inline { 4. } else { 7. }))
            .child(
                div()
                    .font_family(self.mono())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(s.p(font_size))
                    .line_height(s.p(font_size + 3.))
                    .text_color(if live.is_finite() { s.text } else { s.faint })
                    .child(number),
            )
            .child(
                div()
                    .text_color(accent)
                    .text_size(s.p(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(UNITS[i]),
            );
        let meter = div()
            .h(s.p(3.))
            .flex_none()
            .rounded_full()
            .bg(accent.opacity(0.12))
            .child(
                div()
                    .h_full()
                    .w(relative(level))
                    .rounded_full()
                    .bg(accent.opacity(0.83)),
            );
        let mut strip =
            row()
                .w_full()
                .justify_between()
                .text_size(s.p(if compact { 11. } else { 12. }));
        for (n, reading) in [stats.min, stats.mean(), stats.max].into_iter().enumerate() {
            strip = strip.child(
                col()
                    .when(n == 1, |b| b.items_center())
                    .when(n == 2, |b| b.items_end())
                    .child(s.label(self.t(labels[n])).text_size(s.p(11.)))
                    .child(
                        div()
                            .font_family(self.mono())
                            .text_color(if stats.count > 0 { s.text } else { s.faint })
                            .child(value(reading, digits.min(3))),
                    ),
            );
        }
        let card = s
            .card()
            .flex_none()
            .h(s.p(height))
            .justify_between()
            .px(s.p(if compact { 10. } else { 14. }))
            .py(s.p(if short { 5. } else { 8. }));
        let card = if inline {
            card.child(title.child(reading))
        } else {
            card.child(title).child(reading)
        };
        card.child(meter).child(strip)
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
        let compact = self.size.height < 735.;
        let gap = if compact { 6. } else { 8. };
        let height = ((self.size.height - 155. - 4. * gap - if compact { 136. } else { 151. })
            / 4.)
            .clamp(71., 158.);
        let mut side = col()
            .id("readings")
            .h_full()
            .w(s.p(width))
            .flex_none()
            .gap(s.p(gap))
            .overflow_y_scroll()
            .track_scroll(&self.chart.readings_scroll)
            .children((0..4).map(|i| self.reading(i, live[i], stats.signals[i], height, width)));
        let mut energy = s
            .card()
            .gap(s.p(5.))
            .px(s.p(13.))
            .py(s.p(if compact { 8. } else { 11. }))
            .flex_none();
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

        let mut signals = col()
            .mt(s.p(if compact { 1. } else { 4. }))
            .pt(s.p(if compact { 5. } else { 8. }))
            .border_t_1()
            .border_color(s.grid)
            .gap(s.p(if compact { 3. } else { 5. }))
            .flex_none()
            .child(s.label(self.t("signals")));
        for i in [4, 6] {
            signals = signals.child(
                row()
                    .gap(s.p(if width < 225. { 8. } else { 16. }))
                    .children([i, i + 1].map(|channel| {
                        row()
                            .flex_1()
                            .gap(s.p(3.))
                            .text_size(s.p(if width < 225. { 11. } else { 12. }))
                            .font_family(self.mono())
                            .child(
                                div()
                                    .text_color(s.colors[channel])
                                    .child(self.t(LABELS[channel])),
                            )
                            .child(spacer())
                            .child(value(live[channel], 2))
                            .child(s.label("V"))
                    })),
            );
        }
        side = side.child(energy.child(signals));
        side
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
                        .size(s.p(if tiny { 6. } else { 8. }))
                        .rounded_full()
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
            .min_h(s.p(if tiny { 37. } else { 48. }))
            .px(s.p(if tiny { 5. } else { 16. }))
            .text_color(s.muted)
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
                    .rounded(s.p(7.))
                    .bg(s.panel)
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
                        s.button("marker-list", "", "", enabled(has_marks, Kind::Flat))
                            .child(s.chevron(self.panel == Some(Panel::Markers)))
                            .px(s.p(5.))
                            .tooltip(tip(self.t("markerList")))
                            .when(has_marks, |b| b.flyout(Panel::Markers, cx)),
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
            .px(s.p(16.))
            .pt(s.p(if short { 3. } else { 10. }))
            .border_t_1()
            .border_color(s.grid)
            .pb(s.p(if short { 6. } else { 13. }))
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
                .p(s.p(if short { 5. } else { 12. }))
                .child(self.sidebar(width))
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
                    s.card()
                        .flex_1()
                        .min_w_0()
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
