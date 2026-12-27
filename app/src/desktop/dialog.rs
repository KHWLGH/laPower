// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::DeviceFamily;
use shell::tip;
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(super) struct Form {
    id: usize,
    pub focus: bool,
    pub return_focus: Option<FocusHandle>,
    pub anchor: Option<Bounds<Pixels>>,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    pub scroll: ScrollHandle,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Panel {
    Info,
    Csv,
    Display,
    PdOptions,
    AutoPause,
    Temperature,
    Marker(usize, bool),
    Markers,
    Clear(bool),
    Import(bool),
    Recovery,
    DeleteRecovery(usize),
    Exit,
    UnsavedExit,
    Report,
    ProtocolReport,
    Scan(bool),
    Shortcut(&'static str),
    Font(&'static str),
    Number(&'static str),
    Licenses,
    License(usize),
    Reset,
}

const OPACITY: [&str; 4] = [
    "opacityVoltage",
    "opacityCurrent",
    "opacityPower",
    "opacityTemp",
];

fn format_step_value(value: f64, signed: bool) -> String {
    let clean = if value.abs() < 1e-6 { 0. } else { value };
    let text = if (clean - clean.round()).abs() < 1e-6 {
        format!("{:.0}", clean.round())
    } else {
        format!("{clean:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    };
    if signed && clean > 0. {
        format!("+{text}")
    } else {
        text
    }
}

fn step_clamped(previous: f64, delta: f64, min: f64, max: f64) -> f64 {
    let raw = previous + delta;
    let next = if previous * raw < 0. { 0. } else { raw };
    ((next.clamp(min, max)) * 100.).round() / 100.
}

impl Desktop {
    pub(super) fn open_at(&mut self, panel: Panel, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        self.open(panel, cx);
        self.form.anchor = Some(bounds);
    }

    pub(super) fn open(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.menu = None;
        self.form.anchor = None;
        if !matches!(panel, Panel::Report | Panel::ProtocolReport) {
            self.reports.close();
        }
        self.clear_dialog_fields();
        self.chart.cursor = None;
        self.panel = Some(panel);
        if matches!(panel, Panel::Font(_)) {
            self.filter_fonts(cx);
        }
        self.form.id = self.form.id.wrapping_add(1);
        self.form.scroll.set_offset(Point::default());
        self.form.focus = true;
        cx.notify();
    }

    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.reports.close();
        self.menu = None;
        self.form.anchor = None;
        self.panel = None;
        self.form.focus = true;
        self.chart.pending_label = None;
        self.clear_dialog_fields();
        cx.notify();
    }

    fn clear_dialog_fields(&mut self) {
        self.fields.retain(|key, _| {
            matches!(
                *key,
                "pdFilter"
                    | "voltage"
                    | "current"
                    | "position"
                    | "command"
                    | "payload"
                    | "pdCmd"
                    | "ufcsCmd"
                    | "historySearch"
            )
        });
    }

    pub(super) fn flag(
        &self,
        key: &'static str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.skin
            .toggle(key, self.t(label), self.prefs.flag(key))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set(key, !this.prefs.flag(key), cx);
                if key == "statsRange" {
                    this.update_range_stats(cx);
                }
            }))
    }

    pub(super) fn sync_auto_pause_field(&mut self, key: &str, text: &str, cx: &mut Context<Self>) {
        if let Ok(n) = text.trim().parse::<f64>() {
            if (0. ..=1e9).contains(&n) {
                self.prefs.values["autoPause"][key] = n.into();
                self.save(cx);
                return;
            }
        }
        cx.notify();
    }

    pub(super) fn sync_temp_field(&mut self, key: &str, text: &str, cx: &mut Context<Self>) {
        if self.connection.temp_on || self.connection.temp_busy {
            return;
        }
        let trimmed = text.trim();
        match key {
            "tempIp" if !trimmed.is_empty() => {
                self.prefs.values["tempIp"] = trimmed.into();
                self.save(cx);
            }
            "tempPort" => {
                if let Some(port) = trimmed.parse::<u16>().ok().filter(|&p| p > 0) {
                    self.prefs.values["tempPort"] = port.into();
                    self.save(cx);
                } else {
                    cx.notify();
                }
            }
            _ => cx.notify(),
        }
    }

    pub(super) fn dialog(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        use Panel::*;
        let s = self.skin;
        let anchored_popup = self.form.anchor.is_some();
        let (title, width): (&str, f32) = match panel {
            Info => ("deviceInfo", 332.),
            Csv => ("exportOptions", 280.),
            Display => ("displayChannels", 448.),
            PdOptions => ("pdAnalysis", 236.),
            AutoPause => ("autoPauseSettings", 286.),
            Temperature => ("temperatureSettings", 308.),
            Marker(_, add) => (
                if add {
                    "addMarkerTitle"
                } else {
                    "renameMarker"
                },
                420.,
            ),
            Markers => ("markerList", 316.),
            Clear(_) => ("confirmReset", 440.),
            Import(pd) => (if pd { "pdImportTitle" } else { "importCsv" }, 480.),
            Recovery => ("recover", 550.),
            DeleteRecovery(_) => ("delete", 410.),
            Exit | UnsavedExit => ("confirmExit", 380.),
            Report => ("videoExportTitle", 580.),
            ProtocolReport => ("protocolReportTitle", 540.),
            Scan(full) => (if full { "fullScan" } else { "scan" }, 480.),
            Shortcut(_) => ("shortcuts", 420.),
            Font(_) => ("fontSearch", 344.),
            Number(key) => (
                match key {
                    "uiScalePercent" => "uiScale",
                    "recordLimitMb" => "recordLimit",
                    "chartHeadroomPercent" => "headroom",
                    _ => key,
                },
                226.,
            ),
            Licenses => ("openSourceLicenses", 720.),
            License(_) => ("license", 740.),
            Reset => ("confirmReset", 410.),
        };
        let mut body = col()
            .gap(s.p(if anchored_popup { 8. } else { 12. }))
            .w_full();
        let mut accept = None;
        match panel {
            Info => {
                body = body.child(
                    s.section_label(self.t("deviceInfo"))
                        .text_size(s.p(11.))
                        .text_color(s.faint),
                );
                if let Some(device) = self.connection.device() {
                    let model = device
                        .model_description
                        .as_ref()
                        .map(|d| self.prefs.error(d))
                        .unwrap_or_else(|| device.model_name.clone());
                    body = body.child(s.heading(model).text_size(s.p(13.5)));
                    let identity = [
                        ("VID".to_owned(), format!("{:04X}", device.vid)),
                        ("PID".to_owned(), format!("{:04X}", device.pid)),
                        (
                            self.t("deviceSerial"),
                            device.serial_number.clone().unwrap_or_else(|| "—".into()),
                        ),
                        (
                            "USB".to_owned(),
                            device.usb_port.clone().unwrap_or_else(|| "—".into()),
                        ),
                        (self.t("sampleRate"), format!("≤ {} Hz", device.max_rate_hz)),
                    ];
                    let mut table = col().w_full().border_t_1().border_color(s.grid);
                    for (name, value) in identity {
                        table = table.child(
                            row()
                                .justify_between()
                                .gap(s.p(8.))
                                .py(s.p(4.))
                                .border_b_1()
                                .border_color(s.grid)
                                .child(s.label(name).text_size(s.p(11.5)))
                                .child(
                                    self.num(value)
                                        .min_w_0()
                                        .truncate()
                                        .text_size(s.p(12.))
                                        .text_color(s.ink),
                                ),
                        );
                    }
                    body = body.child(table).child(
                        s.label(self.t(if device.family == DeviceFamily::Km003c {
                            "devicePowerNote"
                        } else {
                            "deviceHidNote"
                        }))
                        .text_size(s.p(11.5)),
                    );
                } else {
                    body = body.child(s.label(self.t("noDeviceSelected")).text_size(s.p(12.)));
                }
            }
            PdOptions => body = self.pd_options(true, cx).gap(s.p(4.)),
            Csv => {
                let has_temp = self.data.summary.readings().signals[3].count > 0;
                let has_device = !self.data.source.devices.is_empty();
                let marker_count = self
                    .data
                    .markers
                    .keys()
                    .filter(|&&idx| idx < self.data.len())
                    .count();
                body = body.gap(s.p(4.)).child(
                    s.section_label(self.t("exportOptions"))
                        .text_size(s.p(11.))
                        .text_color(s.faint)
                        .px(s.p(3.)),
                );
                for (key, label) in [
                    ("withTemp", "exportIncludeTemperature"),
                    ("withDeviceInfo", "exportIncludeDevice"),
                    ("withMarkers", "exportIncludeMarkers"),
                ] {
                    let on = self.prefs.values["csvExportOptions"][key] == true;
                    let indicator = match key {
                        "withTemp" => s
                            .dot(if has_temp {
                                s.ok
                            } else {
                                s.faint.opacity(0.45)
                            })
                            .into_any_element(),
                        "withDeviceInfo" => s
                            .dot(if has_device {
                                s.ok
                            } else {
                                s.faint.opacity(0.45)
                            })
                            .into_any_element(),
                        _ => self
                            .num(marker_count.to_string())
                            .text_size(s.p(11.))
                            .text_color(if marker_count > 0 { s.muted } else { s.faint })
                            .into_any_element(),
                    };
                    body = body.child(
                        row()
                            .reveal_on_tab(&self.form.scroll)
                            .justify_between()
                            .gap(s.p(8.))
                            .pr(s.p(4.))
                            .child(s.toggle(key, self.t(label), on).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.prefs.values["csvExportOptions"][key] = (!on).into();
                                    this.save(cx);
                                },
                            )))
                            .child(indicator),
                    );
                }
                let ready = !self.files.busy
                    && !self.files.importing
                    && !self.data.is_empty()
                    && self.pd.count() > 0;
                body = body.child(s.hairline_h().my(s.p(3.))).child(
                    s.button(
                        "both",
                        "arrow-export",
                        self.t("exportBoth"),
                        enabled(ready, Kind::Flat),
                    )
                    .w_full()
                    .justify_start()
                    .px(s.p(6.))
                    .reveal_on_tab(&self.form.scroll)
                    .when(ready, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| this.export_data(false, true, cx)))
                    }),
                );
                if !ready {
                    body = body.child(
                        s.label(self.t("exportBothMissing"))
                            .px(s.p(4.))
                            .text_size(s.p(11.)),
                    );
                }
                if !self.prefs.flag("pdFollowRecording") {
                    body = body.child(
                        s.label(self.t("exportBothUnlinked"))
                            .px(s.p(4.))
                            .text_size(s.p(11.)),
                    );
                }
            }
            Display => body = self.display_options(cx),
            AutoPause => {
                let ap = self.prefs.values["autoPause"].clone();
                const CONDITIONS: [(&str, &str, &str); 4] = [
                    ("none", "none", ""),
                    ("voltage", "voltageBelow", "V"),
                    ("current", "currentBelow", "A"),
                    ("power", "powerBelow", "W"),
                ];
                let selected = CONDITIONS
                    .iter()
                    .position(|(key, _, _)| ap["basis"] == *key)
                    .unwrap_or_default();
                let (_, label, unit) = CONDITIONS[selected];
                body = body.child(
                    row()
                        .reveal_on_tab(&self.form.scroll)
                        .justify_between()
                        .gap(s.p(8.))
                        .child(s.label(self.t("condition")).text_color(s.ink))
                        .child(
                            self.select_button("basis", self.t(label), true)
                                .w(s.p(150.))
                                .on_popup(cx, move |this, anchor, cx| {
                                    let items = CONDITIONS.map(|(_, name, _)| this.t(name));
                                    this.show_menu(
                                        "basis",
                                        anchor,
                                        items,
                                        Some(selected),
                                        cx,
                                        |this, i, cx| {
                                            this.prefs.values["autoPause"]["basis"] =
                                                CONDITIONS[i].0.into();
                                            if CONDITIONS[i].0 == "none" {
                                                this.prefs.values["autoPause"]["enabled"] =
                                                    false.into();
                                            }
                                            this.save(cx);
                                        },
                                    );
                                }),
                        ),
                );
                for (key, label, suffix) in [
                    ("condition", "threshold", unit),
                    ("duration", "holdDuration", "s"),
                ] {
                    let invalid = self.fields.contains_key(key)
                        && !self
                            .value(key, cx)
                            .parse::<f64>()
                            .is_ok_and(|n| (0. ..=1e9).contains(&n));
                    body = body.child(
                        row()
                            .reveal_on_tab(&self.form.scroll)
                            .justify_between()
                            .gap(s.p(8.))
                            .child(s.label(self.t(label)).text_color(s.ink))
                            .child(
                                row()
                                    .gap(s.p(6.))
                                    .child(self.field_with_state(
                                        key,
                                        ap[key].as_f64().unwrap_or_default().to_string(),
                                        "",
                                        122.,
                                        invalid,
                                        cx,
                                    ))
                                    .child(
                                        s.label(suffix)
                                            .font_family(self.mono())
                                            .w(s.p(22.))
                                            .text_size(s.p(11.5)),
                                    ),
                            ),
                    );
                }
            }
            Temperature => {
                let device = self.prefs.text("tempSource") == "device";
                let editable = !self.connection.temp_on && !self.connection.temp_busy;
                let source = s.segments().when(!editable, |b| b.opacity(0.6)).children(
                    [("device", "deviceTemp"), ("external", "externalTemp")].map(
                        |(value, label)| {
                            let selected = (value == "device") == device;
                            let seg = s.seg(value, self.t(label), selected).min_w(s.p(70.));
                            if editable {
                                seg.on_click(cx.listener(move |this, _, _, cx| {
                                    if this.prefs.text("tempSource") != value {
                                        this.set("tempSource", value, cx);
                                    }
                                }))
                            } else {
                                seg.cursor_default()
                            }
                        },
                    ),
                );
                body = body.child(
                    row()
                        .reveal_on_tab(&self.form.scroll)
                        .justify_between()
                        .gap(s.p(8.))
                        .child(s.label(self.t("source")).text_color(s.ink))
                        .child(source),
                );
                if !device {
                    for (key, label, initial) in [
                        ("tempIp", "IP".into(), self.prefs.text("tempIp").to_owned()),
                        (
                            "tempPort",
                            self.t("port"),
                            self.prefs.number("tempPort").to_string(),
                        ),
                    ] {
                        let invalid = self.fields.contains_key(key) && {
                            let text = self.value(key, cx);
                            if key == "tempIp" {
                                text.is_empty()
                            } else {
                                !text.parse::<u16>().is_ok_and(|p| p > 0)
                            }
                        };
                        let line = row()
                            .reveal_on_tab(&self.form.scroll)
                            .justify_between()
                            .gap(s.p(8.))
                            .child(s.label(label).text_color(s.ink));
                        body = body.child(if editable {
                            line.child(self.field_with_state(key, initial, "", 178., invalid, cx))
                        } else {
                            line.child(self.num(initial).text_size(s.p(12.)).text_color(s.muted))
                        });
                    }
                }
                body = body.child(
                    s.label(self.t(if device {
                        "temperatureDeviceHint"
                    } else {
                        "temperatureExternalHint"
                    }))
                    .text_size(s.p(11.5)),
                );
            }
            Marker(index, add) => {
                let text = if add {
                    self.chart.pending_label.clone()
                } else {
                    self.data.markers.get(&index).cloned()
                };
                body = body
                    .child(s.label(self.t(if add {
                        "markerPrompt"
                    } else {
                        "renameMarkerPrompt"
                    })))
                    .child(self.field("label", text.unwrap_or_default(), "", 370., cx));
                accept = Some(if add { "markerAdd" } else { "confirm" });
            }
            Markers => {
                let mut list = col().gap(s.p(2.)).w_full();
                for (&index, label) in self.data.markers.iter() {
                    let time = if index < self.data.len() {
                        shell::time_label(
                            &self.data,
                            self.data.x(index),
                            self.prefs.flag("useSystemTime"),
                        )
                    } else {
                        self.t("markerPending")
                    };
                    list = list.child(
                        row()
                            .reveal_on_tab(&self.form.scroll)
                            .gap(s.p(6.))
                            .child(
                                s.label(time)
                                    .flex_none()
                                    .font_family(self.mono())
                                    .font_features(tabular_features())
                                    .text_size(s.p(11.5)),
                            )
                            .child(
                                s.button(("rename", index), "", label.clone(), Kind::Flat)
                                    .h(s.p(26.))
                                    .px(s.p(6.))
                                    .min_w_0()
                                    .flex_1()
                                    .justify_start()
                                    .truncate()
                                    .tooltip(tip(self.t("renameMarker")))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open(Marker(index, false), cx)
                                    })),
                            )
                            .child(
                                s.button(("delete", index), "dismiss", "", Kind::Flat)
                                    .w(s.p(24.))
                                    .h(s.p(24.))
                                    .px_0()
                                    .tooltip(tip(self.t("deleteMarker")))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save_marker(index, "", false, cx);
                                        if this.data.markers.is_empty() {
                                            this.dismiss(cx);
                                        }
                                    })),
                            ),
                    );
                }
                body = body
                    .child(list)
                    .child(s.hairline_h())
                    .child(s.label(self.t("markerListHint")).text_size(s.p(11.)));
            }
            Clear(pd) => {
                let linked = self.prefs.flag("pdFollowRecording");
                let prompt = if pd {
                    let mut prompt = self
                        .t(if self.pd.count() == 0 {
                            "clearPdPromptEmpty"
                        } else {
                            "clearPdPromptCount"
                        })
                        .replace("{count}", &self.pd.count().to_string());
                    if linked {
                        prompt.push_str(&format!("\n{}", self.t("clearPdLinkedPrompt")));
                    }
                    prompt
                } else {
                    self.t(if linked {
                        "clearChartLinkedPrompt"
                    } else {
                        "clearChartPrompt"
                    })
                };
                body = body.child(prompt);
                accept = Some("clear");
            }
            Import(pd) => {
                let prompt = if pd {
                    "importPdReplace"
                } else if self.recording {
                    "csvImportReplaceRecording"
                } else {
                    "csvImportReplaceData"
                };
                body = body.child(
                    self.t(prompt)
                        .replace("{count}", &self.pd.count().to_string()),
                );
                accept = Some("import");
            }
            Recovery => body = self.recovery_options(cx),
            DeleteRecovery(index) => {
                body = body.child(self.files.recovery_name(index));
                accept = Some("delete");
            }
            Report | ProtocolReport => body = self.report_options(panel == ProtocolReport, cx),
            Scan(full) => {
                body = body
                    .child(
                        div()
                            .text_color(s.danger)
                            .child(self.t("scanDisconnectLoad")),
                    )
                    .child(self.t(if full { "fullScanHint" } else { "scanHint" }));
                accept = Some("confirm");
            }
            Shortcut(id) => {
                body = body.child(self.t("shortcutPress")).child(
                    s.button("unbind", "", self.t("shortcutUnbind"), Kind::Plain)
                        .on_click(cx.listener(move |this, _, _, cx| this.rebind(id, "", cx))),
                );
            }
            Font(key) => body = self.font_list(key, cx),
            Number(key) => {
                let (min, max, _) = settings::numeric_bounds(key);
                let unit = match key {
                    "backgroundBlur" => "px",
                    "recordLimitMb" => "MB",
                    _ => "%",
                };
                let invalid = self.fields.contains_key("number")
                    && !self
                        .value("number", cx)
                        .parse::<f64>()
                        .is_ok_and(|n| (min..=max).contains(&n));
                body = body
                    .gap(s.p(6.))
                    .child(
                        row()
                            .gap(s.p(6.))
                            .child(self.field_with_state(
                                "number",
                                self.prefs.number(key).to_string(),
                                "",
                                120.,
                                invalid,
                                cx,
                            ))
                            .child(
                                s.label(unit)
                                    .font_family(self.mono())
                                    .text_size(s.p(11.5))
                                    .flex_none(),
                            )
                            .child(spacer())
                            .child(
                                s.button("accept", "", "✓", Kind::Primary)
                                    .w(s.p(28.))
                                    .h(s.p(28.))
                                    .px_0()
                                    .tooltip(tip(self.t("apply")))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.accept(panel, cx)),
                                    ),
                            ),
                    )
                    .child(
                        s.label(format!("{min} – {max} {unit}"))
                            .font_family(self.mono())
                            .font_features(tabular_features())
                            .text_size(s.p(11.)),
                    );
            }
            Licenses => body = self.licenses(None, cx),
            License(id) => body = self.licenses(Some(id), cx),
            Reset | Exit | UnsavedExit => {
                body = body.child(self.t(match panel {
                    Reset => "resetPrompt",
                    UnsavedExit => "exitUnsavedPreferences",
                    _ => "exitPrompt",
                }));
                accept = Some("confirm");
            }
        }
        if std::mem::take(&mut self.form.focus) {
            self.form.return_focus = window.focused(cx).filter(|_| self.form.anchor.is_some());
            let key = match panel {
                Marker(..) => "label",
                Number(_) => "number",
                Font(_) => "fontSearch",
                AutoPause => "condition",
                _ => "",
            };
            self.focus_field(key, window, cx);
        }
        if let Some(anchor) = self.form.anchor {
            let compact_pad = matches!(panel, Font(_) | PdOptions | Csv);
            return menu::popover_frame(self.form.id, width, compact_pad, anchor, body, self, cx);
        }
        let max_height = s.p(self.size.height - 32.);
        let mut frame = col()
            .id(("panel", self.form.id))
            .tab_group()
            .track_focus(&self.dialog_focus)
            .w(s.p(width.min(self.size.width - 24.)))
            .max_h(max_height)
            .bg(s.raised)
            .border_1()
            .border_color(s.line_strong)
            .rounded(s.p(10.))
            .shadow_lg()
            .occlude()
            .child(
                row()
                    .h(s.p(if self.size.height < 440. { 34. } else { 44. }))
                    .flex_none()
                    .justify_between()
                    .pl(s.p(14.))
                    .pr(s.p(8.))
                    .border_b_1()
                    .border_color(s.line)
                    .child(s.heading(self.t(title)).text_size(s.p(14.5)))
                    .child(
                        s.button("dismiss", "dismiss", "", Kind::Flat)
                            .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                    ),
            )
            .child(
                div()
                    .id(("dialog-content", self.form.id))
                    .overflow_y_scroll()
                    .track_scroll(&self.form.scroll)
                    .min_h_0()
                    .px(s.p(16.))
                    .py(s.p(if self.size.height < 440. { 8. } else { 16. }))
                    .child(body),
            )
            .child(s.scrollbar(&self.form.scroll, cx));
        if let Some(action) = accept {
            let destructive = matches!(panel, Clear(_) | DeleteRecovery(_) | Reset);
            frame = frame.child(
                row()
                    .justify_end()
                    .flex_none()
                    .px(s.p(14.))
                    .py(s.p(if self.size.height < 440. { 7. } else { 10. }))
                    .border_t_1()
                    .border_color(s.line)
                    .gap(s.p(6.))
                    .child(
                        s.button("cancel", "", self.t("cancel"), Kind::Flat)
                            .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                    )
                    .child(
                        s.button(
                            "accept",
                            "",
                            self.t(action),
                            if destructive {
                                Kind::Danger
                            } else {
                                Kind::Primary
                            },
                        )
                        .min_w(s.p(80.))
                        .on_click(cx.listener(move |this, _, _, cx| this.accept(panel, cx))),
                    ),
            );
        }
        row()
            .absolute()
            .size_full()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .size_full()
                    .bg(rgb(0x000000).opacity(if s.dark { 0.56 } else { 0.24 }))
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.dismiss(cx)),
                    ),
            )
            .child(frame)
    }

    pub(super) fn accept(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.panel != Some(panel) {
            return;
        }
        match panel {
            Panel::AutoPause => {
                for key in ["condition", "duration"] {
                    let Some(n) = self.numeric(key, 0., 1e9, cx) else {
                        return;
                    };
                    self.prefs.values["autoPause"][key] = n.into();
                }
                self.save(cx);
            }
            Panel::Temperature if !self.connection.temp_on && !self.connection.temp_busy => {
                if self.prefs.text("tempSource") == "external" {
                    let ip = self.value("tempIp", cx);
                    if ip.is_empty() {
                        return;
                    }
                    let Some(port) = self
                        .value("tempPort", cx)
                        .parse::<u16>()
                        .ok()
                        .filter(|p| *p > 0)
                    else {
                        self.alert(self.t("enterValidPort"), cx);
                        return;
                    };
                    self.prefs.values["tempIp"] = ip.into();
                    self.prefs.values["tempPort"] = port.into();
                    self.save(cx);
                }
            }
            Panel::Number(key) => {
                let (min, max, _) = settings::numeric_bounds(key);
                let Some(n) = self.numeric("number", min, max, cx) else {
                    return;
                };
                self.apply_number(key, n, cx);
            }
            Panel::Marker(index, add) => {
                let mut label = self.value("label", cx);
                if add && label.is_empty() {
                    label = self.chart.pending_label.take().unwrap_or_default();
                }
                self.save_marker(index, &label, add, cx);
            }
            Panel::Clear(pd) => self.clear_data(pd, cx),
            Panel::Import(_) => self.confirm_import(cx),
            Panel::DeleteRecovery(id) => self.delete_recovery(id, cx),
            Panel::Exit | Panel::UnsavedExit => {
                self.connection.skip_preferences = panel == Panel::UnsavedExit;
                self.closing = true;
                self.run_pending(cx);
            }
            Panel::Reset => self.reset_settings(cx),
            Panel::Scan(full) => self.scan_protocol(full, cx),
            _ => return,
        }
        self.dismiss(cx);
    }

    pub(super) fn numeric(
        &mut self,
        key: &str,
        min: f64,
        max: f64,
        cx: &mut Context<Self>,
    ) -> Option<f64> {
        let result = self
            .value(key, cx)
            .parse::<f64>()
            .ok()
            .filter(|n| (min..=max).contains(n));
        if result.is_none() {
            self.alert(
                self.t("operationFailed").replace(
                    "{detail}",
                    &format!("{}  ({min} – {max})", self.value(key, cx)),
                ),
                cx,
            );
        }
        result
    }
}

impl Desktop {
    fn reset_display(&mut self, cx: &mut Context<Self>) {
        let defaults = Preferences::default();
        for key in ["channelColors", "chartLineWidths", "chartCurveNudge"]
            .into_iter()
            .chain(OPACITY)
        {
            self.prefs.values[key] = defaults.values[key].clone();
        }
        self.save(cx);
    }

    fn color_picker(&mut self, channel: usize, anchor: Bounds<Pixels>, cx: &mut Context<Self>) {
        let defaults = Preferences::default();
        let colors = Skin::palette(&defaults, false)
            .colors
            .into_iter()
            .chain(Skin::palette(&defaults, true).colors)
            .chain(
                [
                    0x18181b, 0x63636b, 0x96969e, 0xececef, 0xdc2626, 0xe5a00d, 0x1b60cc, 0x15803d,
                ]
                .map(|n| Hsla::from(rgb(n))),
            )
            .collect::<Vec<_>>();
        let current_hex = color_hex(self.skin.colors[channel]);
        let current = colors
            .iter()
            .position(|&color| color_hex(color).eq_ignore_ascii_case(&current_hex));
        const KEYS: [&str; 4] = ["voltageColor", "currentColor", "powerColor", "tempColor"];
        self.show_menu(
            KEYS[channel],
            anchor,
            colors.clone(),
            current,
            cx,
            move |this, i, cx| {
                this.prefs.values["channelColors"][SIGNALS[channel]] = color_hex(colors[i]).into();
                this.save(cx);
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn display_stepper(
        &self,
        id: (&'static str, usize),
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
        signed: bool,
        active: bool,
        cx: &Context<Self>,
        apply: impl Fn(&mut Self, f64, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        let s = self.skin;
        let can_dec = active && value > min + 1e-6;
        let can_inc = active && value < max - 1e-6;
        let dec_apply = apply.clone();
        let inc_apply = apply;
        let step_btn = |suffix: &'static str, icon: &'static str, ok: bool| {
            row()
                .id((suffix, id.1))
                .flex_none()
                .justify_center()
                .w(s.p(18.))
                .h_full()
                .when(ok, |b| {
                    b.cursor_pointer()
                        .hover(move |b| b.bg(s.hover))
                        .active(|b| b.opacity(0.75))
                })
                .child(s.icon(icon, 10.).text_color(if ok {
                    s.muted
                } else {
                    s.faint.opacity(0.45)
                }))
        };
        let dec = step_btn(
            match id.0 {
                "fill" => "fill-dec",
                "lw" => "lw-dec",
                _ => "off-dec",
            },
            "subtract",
            can_dec,
        )
        .when(can_dec, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| {
                dec_apply(this, step_clamped(value, -step, min, max), cx);
            }))
        });
        let inc = step_btn(
            match id.0 {
                "fill" => "fill-inc",
                "lw" => "lw-inc",
                _ => "off-inc",
            },
            "add",
            can_inc,
        )
        .when(can_inc, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| {
                inc_apply(this, step_clamped(value, step, min, max), cx);
            }))
        });
        row()
            .flex_none()
            .w(s.p(82.))
            .h(s.p(24.))
            .rounded(s.p(4.))
            .overflow_hidden()
            .bg(if active { s.surface } else { s.bg })
            .border_1()
            .border_color(if active { s.line } else { s.grid })
            .child(dec)
            .child(
                row().flex_1().min_w_0().justify_center().child(
                    self.num(format!("{}{unit}", format_step_value(value, signed)))
                        .text_size(s.p(10.5))
                        .text_color(if active { s.ink } else { s.faint }),
                ),
            )
            .child(inc)
    }

    fn display_options(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let compact = self.size.width < 476.;
        let fill = self.prefs.flag("chartFillEnabled");
        let mut rows = col().gap(s.p(6.)).w_full();
        if !compact {
            rows = rows.child(
                row()
                    .gap(s.p(6.))
                    .px(s.p(2.))
                    .child(div().flex_1().min_w_0())
                    .child(div().w(s.p(26.)).flex_none())
                    .child(
                        s.label(self.t("fillOpacity"))
                            .w(s.p(82.))
                            .flex_none()
                            .truncate()
                            .text_center()
                            .text_size(s.p(11.)),
                    )
                    .child(
                        s.label(self.t("lineWidth"))
                            .w(s.p(82.))
                            .flex_none()
                            .truncate()
                            .text_center()
                            .text_size(s.p(11.)),
                    )
                    .child(
                        s.label(self.t("curveOffset"))
                            .id("curve-offset-head")
                            .w(s.p(82.))
                            .flex_none()
                            .truncate()
                            .text_center()
                            .text_size(s.p(11.))
                            .tooltip(tip(self.t("curveOffsetHint"))),
                    ),
            );
        }
        const COLOR_TIPS: [&str; 4] = ["voltageColor", "currentColor", "powerColor", "tempColor"];
        for (i, key) in ["showVoltage", "showCurrent", "showPower", "showTemp"]
            .into_iter()
            .enumerate()
        {
            let picker = s
                .button(("swatch", i), "", "", Kind::Plain)
                .w(s.p(26.))
                .h(s.p(24.))
                .px_0()
                .tooltip(tip(self.t(COLOR_TIPS[i])))
                .child(
                    div()
                        .size(s.p(14.))
                        .rounded(s.p(3.))
                        .bg(s.colors[i])
                        .border_1()
                        .border_color(s.ink.opacity(0.14)),
                )
                .on_popup(cx, move |this, anchor, cx| this.color_picker(i, anchor, cx));
            let opacity = self.prefs.values[OPACITY[i]].as_f64().unwrap_or(15.);
            let width = self.prefs.values["chartLineWidths"][SIGNALS[i]]
                .as_f64()
                .unwrap_or(1.5);
            let offset = self.prefs.values["chartCurveNudge"][SIGNALS[i]]
                .as_f64()
                .unwrap_or(0.);
            let fill_step = self.display_stepper(
                ("fill", i),
                opacity,
                0.,
                100.,
                5.,
                "%",
                false,
                fill,
                cx,
                move |this, v, cx| {
                    this.prefs.values[OPACITY[i]] = v.into();
                    this.save(cx);
                },
            );
            let width_step = self.display_stepper(
                ("lw", i),
                width,
                0.5,
                6.,
                0.25,
                "px",
                false,
                true,
                cx,
                move |this, v, cx| {
                    this.prefs.values["chartLineWidths"][SIGNALS[i]] = v.into();
                    this.save(cx);
                },
            );
            let offset_step = self.display_stepper(
                ("off", i),
                offset,
                -35.,
                35.,
                5.,
                "%",
                true,
                true,
                cx,
                move |this, v, cx| {
                    this.prefs.values["chartCurveNudge"][SIGNALS[i]] = v.into();
                    this.save(cx);
                },
            );
            rows = rows.child(
                row()
                    .reveal_on_tab(&self.form.scroll)
                    .gap(s.p(6.))
                    .when(compact, |b| b.flex_wrap())
                    .child(
                        self.flag(key, LABELS[i], cx)
                            .flex_1()
                            .min_w(s.p(100.))
                            .text_size(s.p(12.)),
                    )
                    .child(picker)
                    .child(fill_step)
                    .child(width_step)
                    .child(offset_step),
            );
        }
        col()
            .gap(s.p(8.))
            .w_full()
            .child(
                row()
                    .reveal_on_tab(&self.form.scroll)
                    .justify_between()
                    .gap(s.p(8.))
                    .child(
                        self.flag("chartFillEnabled", "chartFillEnabled", cx)
                            .text_size(s.p(12.5)),
                    )
                    .child(
                        s.button(
                            "defaultColors",
                            "arrow-clockwise",
                            self.t("reset"),
                            Kind::Flat,
                        )
                        .h(s.p(24.))
                        .px(s.p(6.))
                        .text_size(s.p(11.5))
                        .text_color(s.muted)
                        .on_click(cx.listener(|this, _, _, cx| this.reset_display(cx))),
                    ),
            )
            .child(rows)
            .child(s.hairline_h())
            .child(
                row()
                    .reveal_on_tab(&self.form.scroll)
                    .flex_wrap()
                    .gap(s.p(14.))
                    .child(self.flag("showDpDn", "showDpDn", cx).text_size(s.p(12.)))
                    .child(self.flag("showCc", "showCc", cx).text_size(s.p(12.))),
            )
            .child(s.hairline_h())
            .child(
                col()
                    .reveal_on_tab(&self.form.scroll)
                    .gap(s.p(4.))
                    .child(
                        self.flag("statsRange", "statsRange", cx)
                            .text_size(s.p(12.)),
                    )
                    .child(
                        self.flag("chartAutoLineWidth", "chartAutoLineWidth", cx)
                            .text_size(s.p(12.)),
                    ),
            )
    }
}
