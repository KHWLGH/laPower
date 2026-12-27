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

const CHANNEL_KEYS: [&str; 8] = [
    "showVoltage",
    "showCurrent",
    "showPower",
    "showTemp",
    "showDpDn",
    "showDpDn",
    "showCc",
    "showCc",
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

    fn toggle_channel(&mut self, channel: usize, cx: &mut Context<Self>) {
        let key = CHANNEL_KEYS[channel.min(CHANNEL_KEYS.len() - 1)];
        self.set(key, !self.prefs.flag(key), cx);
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
                        .border_0()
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
                        .cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .hover(move |b| b.bg(s.hover))
                        .active(|b| b.opacity(0.76))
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
                s.toggle_chip(
                    "temp",
                    "thermometer",
                    label("temperatureService"),
                    temp && !self.connection.temp_busy,
                )
                .when(self.connection.temp_busy, |b| b.opacity(0.5))
                .tooltip(tip(self.t("temperatureService")))
                .when(!self.connection.temp_busy, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.toggle_temp(cx)))
                }),
                "temperatureSettings",
                Panel::Temperature,
                temp,
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn reading(
        &self,
        i: usize,
        live: f64,
        stats: Stats,
        visible: bool,
        compact_h: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let s = self.skin;
        let accent = s.colors[i];
        let digits = if i == 3 { 1 } else { 4 };
        let signed = i == 1 && self.prefs.flag("signedCurrent") && live.is_finite();
        let labels = if self.prefs.locale != "ja" && i == 3 {
            ["minimumTemperature", "average", "maximumTemperature"]
        } else {
            ["minimum", "average", "maximum"]
        };
        let compact = width < 224.;
        let number = value(live, digits);
        let available = (width - if compact { 92. } else { 108. }).max(60.);
        let font_size =
            (available / (number.chars().count().max(1) as f32 * 0.62)).min(if compact_h {
                18.5
            } else if compact {
                19.5
            } else {
                21.
            });
        let unit_size: f32 = if compact_h { 11. } else { 12. };
        let unit_lift = ((font_size - unit_size) * 0.16).max(0.);

        let mut header = row()
            .gap(s.p(6.))
            .min_w_0()
            .child(s.dot(if visible {
                accent
            } else {
                s.faint.opacity(0.45)
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(s.p(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if visible { s.muted } else { s.faint })
                    .child(self.t(LABELS[i])),
            );
        if i == 3 {
            let on = self.connection.temp_on;
            header = header.child(
                row()
                    .id("temp-status")
                    .flex_none()
                    .gap(s.p(4.))
                    .tooltip(tip(self.t(if on { "connected" } else { "disconnected" })))
                    .child(div().flex_none().size(s.p(5.)).rounded_full().bg(if on {
                        s.live
                    } else {
                        s.faint.opacity(0.5)
                    }))
                    .when(!compact && self.prefs.locale != "en" && !on, |b| {
                        b.child(
                            div()
                                .text_size(s.p(10.5))
                                .text_color(s.faint)
                                .child(self.t("disconnected")),
                        )
                    }),
            );
        } else if signed {
            header = header.child(
                div()
                    .id("current-dir")
                    .flex_none()
                    .text_size(s.p(11.))
                    .text_color(if visible { accent } else { s.faint })
                    .tooltip(tip(self.t(if live < 0. {
                        "reverseCurrent"
                    } else {
                        "forwardCurrent"
                    })))
                    .child(if live < 0. { "←" } else { "→" }),
            );
        }

        let reading = div()
            .flex()
            .items_end()
            .justify_end()
            .flex_none()
            .gap(s.p(3.))
            .child(
                self.num(number)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(s.p(font_size))
                    .line_height(s.p(font_size * 1.06))
                    .text_color(if !live.is_finite() {
                        s.faint
                    } else if visible {
                        s.ink
                    } else {
                        s.muted
                    }),
            )
            .child(
                div()
                    .w(s.p(18.))
                    .pb(s.p(unit_lift))
                    .text_size(s.p(unit_size))
                    .line_height(s.p(unit_size * 1.06))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(if visible { s.muted } else { s.faint })
                    .child(UNITS[i]),
            );

        // Full-width compact micro-row spanning left-to-right seamlessly.
        let stat_size = if compact { 10. } else { 10.5 };
        let mut stats_row = row()
            .w_full()
            .justify_between()
            .gap(s.p(4.))
            .text_size(s.p(stat_size));
        for (n, stat_val) in [stats.min, stats.mean(), stats.max].into_iter().enumerate() {
            stats_row = stats_row.child(
                row()
                    .flex_none()
                    .gap(s.p(3.))
                    .child(div().text_color(s.faint).child(self.t(labels[n])))
                    .child(self.num(value(stat_val, digits.min(3))).text_color(
                        if stats.count > 0 && visible {
                            s.muted
                        } else {
                            s.faint
                        },
                    )),
            );
        }

        col()
            .id(("channel-badge", i))
            .flex_none()
            .w_full()
            .gap(s.p(if compact_h { 4. } else { 6. }))
            .px(s.p(if compact { 11. } else { 14. }))
            .py(s.p(if compact_h { 7. } else { 10. }))
            .cursor_pointer()
            .when(!visible, |b| b.opacity(0.62))
            .hover(move |b| b.bg(s.hover.opacity(if s.dark { 0.45 } else { 0.55 })))
            .active(|b| b.opacity(0.84))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_channel(i, cx)))
            .child(
                row()
                    .w_full()
                    .gap(s.p(6.))
                    .child(header)
                    .child(spacer())
                    .child(reading),
            )
            .child(stats_row)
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

    fn sidebar(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let visible = self.prefs.channels();
        let stats = self
            .chart
            .summary
            .as_ref()
            .map(|(_, s)| *s)
            .unwrap_or_else(|| self.data.summary.readings());
        let live = self.readings();
        let (left, right) = self.chart.range(&self.data);
        let span = if self.data.is_empty() {
            0.
        } else if self.chart.summary.is_some() {
            (right - left).max(0.)
        } else {
            self.data.last_x()
        };
        let compact = self.size.height < 640.;
        let narrow = width < 224.;

        let mut rail = col()
            .id("readings")
            .h_full()
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.chart.readings_scroll);
        for i in 0..4 {
            rail = rail
                .child(self.reading(i, live[i], stats.signals[i], visible[i], compact, width, cx))
                .child(s.inset_divider());
        }

        // Calm tabular summary section (Energy, Capacity, Duration).
        let mut summary = col()
            .flex_none()
            .px(s.p(if narrow { 11. } else { 14. }))
            .py(s.p(if compact { 8. } else { 10. }))
            .gap(s.p(if compact { 4. } else { 5. }));
        for (key, reading, unit) in [
            ("energy", value(stats.energy.wh, 4), Some("Wh")),
            ("capacity", value(stats.energy.mah, 2), Some("mAh")),
            ("duration", SharedString::from(duration(span)), None),
        ] {
            let val_size: f32 = if compact || narrow { 13. } else { 14. };
            let unit_size: f32 = 11.;
            let unit_lift = ((val_size - unit_size) * 0.16).max(0.);
            let mut line = row()
                .gap(s.p(6.))
                .child(s.label(self.t(key)).text_size(s.p(11.5)))
                .child(spacer());
            if let Some(unit) = unit {
                line = line.child(
                    div()
                        .flex()
                        .items_end()
                        .gap(s.p(4.))
                        .child(
                            self.num(reading)
                                .text_size(s.p(val_size))
                                .line_height(s.p(val_size * 1.1))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(s.ink),
                        )
                        .child(
                            div()
                                .w(s.p(28.))
                                .pb(s.p(unit_lift))
                                .text_size(s.p(unit_size))
                                .line_height(s.p(unit_size * 1.1))
                                .text_color(s.faint)
                                .child(unit),
                        ),
                );
            } else {
                line = line.child(
                    self.num(reading)
                        .text_size(s.p(val_size - 0.5))
                        .line_height(s.p((val_size - 0.5) * 1.1))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(s.muted),
                );
            }
            summary = summary.child(line);
        }

        let mut signals = col()
            .flex_none()
            .px(s.p(if narrow { 11. } else { 14. }))
            .py(s.p(if compact { 7. } else { 9. }))
            .gap(s.p(if compact { 3. } else { 4. }))
            .child(s.section_label(self.t("signals")).text_color(s.faint));
        for pair in [4usize, 6usize] {
            let active_pair = visible[pair];
            signals = signals.child(
                row()
                    .id(("signal-pair", pair))
                    .rounded(s.p(4.))
                    .px(s.p(2.))
                    .py(s.p(1.5))
                    .gap(s.p(if narrow { 8. } else { 14. }))
                    .cursor_pointer()
                    .when(!active_pair, |b| b.opacity(0.55))
                    .hover(move |b| b.bg(s.hover.opacity(0.55)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_channel(pair, cx)))
                    .children([pair, pair + 1].map(|channel| {
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap(s.p(4.))
                            .text_size(s.p(if narrow { 11. } else { 11.5 }))
                            .child(s.dot(if active_pair {
                                s.colors[channel]
                            } else {
                                s.faint
                            }))
                            .child(
                                div()
                                    .font_family(self.mono())
                                    .text_color(s.muted)
                                    .child(self.t(LABELS[channel])),
                            )
                            .child(spacer())
                            .child(self.num(value(live[channel], 2)).text_color(
                                if live[channel].is_finite() {
                                    s.ink
                                } else {
                                    s.faint
                                },
                            ))
                            .child(div().text_size(s.p(10.5)).text_color(s.faint).child("V"))
                    })),
            );
        }

        rail = rail.child(summary).child(s.inset_divider()).child(signals);
        s.dock_panel()
            .relative()
            .flex_none()
            .h_full()
            .w(s.p(width))
            .child(
                row()
                    .min_h_0()
                    .flex_1()
                    .child(rail)
                    .child(s.scrollbar(&self.chart.readings_scroll, cx)),
            )
    }

    fn legend(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let visible = self.prefs.channels();
        let narrow = self.size.width < 1100.;
        let tiny = self.size.width < 690.;
        let can_mark = self.recording || !self.data.is_empty();
        let has_marks = !self.data.markers.is_empty();

        let items = (0..8).map(|i| {
            let on = visible[i];
            let label = if (narrow || tiny) && i < 4 {
                UNITS[i].to_owned()
            } else {
                self.t(LABELS[i])
            };
            s.channel_badge(i, label)
                .id(("legend-ch", i))
                .cursor_pointer()
                .when(!on, |b| b.opacity(0.36))
                .active(|b| b.opacity(0.75))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_channel(i, cx)))
        });

        row()
            .flex_none()
            .gap(s.p(if tiny { 4. } else { 8. }))
            .min_h(s.p(if tiny { 28. } else { 32. }))
            .px(s.p(if tiny { 6. } else { 10. }))
            .py(s.p(3.))
            .bg(s.panel)
            .child(
                row()
                    .flex_wrap()
                    .min_w_0()
                    .gap(s.p(if tiny { 2. } else { 3. }))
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
            .px(s.p(10.))
            .pt(s.p(if short { 4. } else { 6. }))
            .pb(s.p(if short { 5. } else { 8. }))
            .gap(s.p(4.))
            .bg(s.chrome.opacity(0.45))
            .flex_none()
            .when(!short, |b| {
                b.child(
                    row()
                        .justify_between()
                        .text_color(s.muted)
                        .text_size(s.p(11.))
                        .child(self.num(time_label(&self.data, left, wall)))
                        .when(self.size.width > 770., |b| {
                            b.child(s.label(caption).text_size(s.p(11.)))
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
                .child(self.sidebar(width, cx))
                .child(
                    row()
                        .id("readings-drag")
                        .justify_center()
                        .flex_none()
                        .w(s.p(5.))
                        .h_full()
                        .bg(s.panel)
                        .cursor(CursorStyle::ResizeColumn)
                        .tooltip(tip(self.t("adjustReadings")))
                        .group("resize-readings")
                        .child(
                            s.hairline_v()
                                .group_hover("resize-readings", move |b| b.w(px(2.)).bg(s.hot)),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, _, _| {
                                this.resize_readings(e.position.x, width)
                            }),
                        ),
                )
                .child(
                    s.dock_panel()
                        .flex_1()
                        .min_w_0()
                        .child(self.legend(cx))
                        .child(s.hairline_h())
                        .child(plot)
                        .child(s.hairline_h())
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
