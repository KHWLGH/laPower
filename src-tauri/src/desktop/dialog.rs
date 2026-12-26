// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::DeviceFamily;
use shell::tip;

#[derive(Default)]
pub(super) struct Form {
    id: usize,
    pub focus: bool,
    draft: Value,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Panel {
    Devices,
    Info,
    Rate,
    Csv,
    Display,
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
    Choice(&'static str),
    Shortcut(&'static str),
    Font(&'static str),
    Number(&'static str),
    Licenses,
    License(usize),
    Reset,
}

impl Desktop {
    pub(super) fn open(&mut self, panel: Panel, cx: &mut Context<Self>) {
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
        self.form.focus = true;
        self.form.draft = match panel {
            Panel::AutoPause => self.prefs.values["autoPause"].clone(),
            Panel::Temperature => self.prefs.values["tempSource"].clone(),
            Panel::Display => self.prefs.values.clone(),
            _ => Value::Null,
        };
        cx.notify();
    }

    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.reports.close();
        self.panel = None;
        self.form.focus = true;
        self.form.draft = Value::Null;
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
        if self.panel == Some(Panel::Display) {
            let value = self.form.draft[key] == true;
            return self
                .skin
                .toggle(key, self.t(label), value)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.form.draft[key] = (!value).into();
                    cx.notify();
                }));
        }
        self.skin
            .toggle(key, self.t(label), self.prefs.flag(key))
            .on_click(cx.listener(move |this, _, _, cx| this.set(key, !this.prefs.flag(key), cx)))
    }

    pub(super) fn dialog(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use Panel::*;
        let s = self.skin;
        let (title, width): (&str, f32) = match panel {
            Devices => ("selectDevice", 440.),
            Info => ("deviceInfo", 480.),
            Rate => ("sampleRate", 330.),
            Csv => ("exportOptions", 435.),
            Display => ("displayChannels", 730.),
            AutoPause => ("autoPauseSettings", 480.),
            Temperature => ("temperatureSettings", 480.),
            Marker(_, add) => (
                if add {
                    "addMarkerTitle"
                } else {
                    "renameMarker"
                },
                420.,
            ),
            Markers => ("markerList", 520.),
            Clear(_) => ("confirmReset", 440.),
            Import(pd) => (if pd { "pdImportTitle" } else { "importCsv" }, 480.),
            Recovery => ("recover", 550.),
            DeleteRecovery(_) => ("delete", 410.),
            Exit | UnsavedExit => ("confirmExit", 380.),
            Report => ("videoExportTitle", 700.),
            ProtocolReport => ("protocolReportTitle", 540.),
            Scan(full) => (if full { "fullScan" } else { "scan" }, 480.),
            Choice(key) => (key, 380.),
            Shortcut(_) => ("shortcuts", 420.),
            Font(_) => ("fontSearch", 510.),
            Number(key) => (
                match key {
                    "uiScalePercent" => "uiScale",
                    "recordLimitMb" => "recordLimit",
                    "chartHeadroomPercent" => "headroom",
                    _ => key,
                },
                360.,
            ),
            Licenses => ("openSourceLicenses", 720.),
            License(_) => ("license", 740.),
            Reset => ("confirmReset", 410.),
        };
        let mut body = col().gap(s.p(12.)).w_full();
        let mut accept = None;
        match panel {
            Devices => {
                for (i, d) in self.connection.devices.iter().enumerate() {
                    body = body.child(
                        s.button(
                            ("device", i),
                            "",
                            d.display_name.clone(),
                            active(i == self.connection.selected),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.connection.selected = i;
                            this.dismiss(cx);
                        })),
                    );
                }
                if self.connection.devices.is_empty() {
                    body = body.child(self.t("noDeviceSelected"));
                }
                body = body.child(
                    s.button(
                        "refresh-devices",
                        "arrow-clockwise",
                        self.t("refreshDevices"),
                        Kind::Plain,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_devices(cx))),
                );
            }
            Info => {
                if let Some(device) = self.connection.device() {
                    let model = device
                        .model_description
                        .as_ref()
                        .map(|d| self.prefs.error(d))
                        .unwrap_or_else(|| device.model_name.clone());
                    body = body.child(s.heading(model));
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
                    for (name, value) in identity {
                        body = body.child(
                            row()
                                .justify_between()
                                .child(s.label(name))
                                .child(div().font_family(self.mono()).child(value)),
                        );
                    }
                    body = body.child(s.label(self.t(if device.family == DeviceFamily::Km003c {
                        "devicePowerNote"
                    } else {
                        "deviceHidNote"
                    })));
                } else {
                    body = body.child(self.t("noDeviceSelected"));
                }
            }
            Rate => {
                body = body.gap(s.p(3.));
                for (interval, key) in monitor::RATES {
                    let available = interval >= 10 || self.connection.high_rate();
                    body = body.child(
                        s.button(
                            key,
                            "",
                            self.t(key),
                            enabled(available, active(self.prefs.rate() == interval)),
                        )
                        .justify_start()
                        .when(available, |b| {
                            b.on_click(
                                cx.listener(move |this, _, _, cx| this.change_rate(interval, cx)),
                            )
                        }),
                    );
                }
            }
            Csv => {
                for (key, label) in [
                    ("withTemp", "exportIncludeTemperature"),
                    ("withDeviceInfo", "exportIncludeDevice"),
                    ("withMarkers", "exportIncludeMarkers"),
                ] {
                    let on = self.prefs.values["csvExportOptions"][key] == true;
                    body = body.child(s.toggle(key, self.t(label), on).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.prefs.values["csvExportOptions"][key] = (!on).into();
                            this.save(cx);
                        },
                    )));
                }
                if !self.prefs.flag("pdFollowRecording") {
                    body = body.child(s.label(self.t("exportBothUnlinked")));
                }
                body = body.child(
                    s.button("both", "arrow-export", self.t("exportBoth"), Kind::Plain)
                        .on_click(cx.listener(|this, _, _, cx| this.export_data(false, true, cx))),
                );
            }
            Display => {
                body = self.display_options(cx);
                accept = Some("apply");
            }
            AutoPause => {
                let ap = self.form.draft.clone();
                let mut choices = row().gap(s.p(4.)).flex_wrap();
                for (basis, label) in [
                    ("none", "none"),
                    ("voltage", "voltageBelow"),
                    ("current", "currentBelow"),
                    ("power", "powerBelow"),
                ] {
                    choices = choices.child(
                        s.button(label, "", self.t(label), active(ap["basis"] == basis))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.form.draft["basis"] = basis.into();
                                cx.notify();
                            })),
                    );
                }
                body = body.child(choices);
                for (key, label) in [("condition", "threshold"), ("duration", "holdDuration")] {
                    body = body.child(row().justify_between().child(self.t(label)).child(
                        self.field(
                            key,
                            ap[key].as_f64().unwrap_or_default().to_string(),
                            "",
                            144.,
                            cx,
                        ),
                    ));
                }
                accept = Some("apply");
            }
            Temperature => {
                let device = self.form.draft == "device";
                let editable = !self.connection.temp_on && !self.connection.temp_busy;
                let mut choices = row().gap(s.p(6.));
                for (key, label) in [("device", "deviceTemp"), ("external", "externalTemp")] {
                    choices = choices.child(
                        s.button(label, "", self.t(label), active(self.form.draft == key))
                            .when(editable, |b| {
                                b.on_click(cx.listener(move |this, _, _, cx| {
                                    this.form.draft = key.into();
                                    cx.notify();
                                }))
                            }),
                    );
                }
                body = body.child(choices).child(s.label(self.t(if device {
                    "temperatureDeviceHint"
                } else {
                    "temperatureExternalHint"
                })));
                if !device {
                    for (key, label, initial) in [
                        ("tempIp", "IP".into(), self.prefs.text("tempIp").to_owned()),
                        (
                            "tempPort",
                            self.t("port"),
                            self.prefs.number("tempPort").to_string(),
                        ),
                    ] {
                        let line = row().justify_between().child(label);
                        body = body.child(if editable {
                            line.child(self.field(key, initial, "", 200., cx))
                        } else {
                            line.child(initial)
                        });
                    }
                }
                if editable {
                    accept = Some("apply");
                }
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
                body = body.child(s.label(self.t("markerListHint")));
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
                    body = body.child(
                        row()
                            .gap(s.p(8.))
                            .child(s.label(time).font_family(self.mono()))
                            .child(
                                s.button(("rename", index), "", label.clone(), Kind::Flat)
                                    .min_w_0()
                                    .flex_1()
                                    .justify_start()
                                    .truncate()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open(Marker(index, false), cx)
                                    })),
                            )
                            .child(
                                s.button(("delete", index), "delete", "", Kind::Flat)
                                    .tooltip(tip(self.t("deleteMarker")))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save_marker(index, "", false, cx)
                                    })),
                            ),
                    );
                }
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
            Choice(key) => body = self.protocol_choices(key, cx),
            Shortcut(id) => {
                body = body.child(self.t("shortcutPress")).child(
                    s.button("unbind", "", self.t("shortcutUnbind"), Kind::Plain)
                        .on_click(cx.listener(move |this, _, _, cx| this.rebind(id, "", cx))),
                );
            }
            Font(key) => body = self.font_list(key, cx),
            Number(key) => {
                let (min, max, _) = settings::numeric_bounds(key);
                body = body
                    .child(s.label(format!("{min} – {max}")))
                    .child(self.field("number", self.prefs.number(key).to_string(), "", 310., cx));
                accept = Some("apply");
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
            let key = match panel {
                Marker(..) => "label",
                Number(_) => "number",
                Font(_) => "fontSearch",
                AutoPause => "condition",
                _ => "",
            };
            self.focus_field(key, window, cx);
        }
        let mut frame = col()
            .w(s.p(width.min(self.size.width - 24.)))
            .max_h(s.p(self.size.height - 30.))
            .bg(s.panel)
            .border_1()
            .border_color(s.line)
            .rounded(s.p(6.))
            .shadow_lg()
            .occlude()
            .child(
                row()
                    .h(s.p(48.))
                    .flex_none()
                    .justify_between()
                    .px(s.p(17.))
                    .border_b_1()
                    .border_color(s.line)
                    .child(s.heading(self.t(title)))
                    .child(
                        s.button("dismiss", "dismiss", "", Kind::Flat)
                            .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                    ),
            )
            .child(
                div()
                    .id(("dialog-content", self.form.id))
                    .overflow_y_scroll()
                    .when_some(
                        match panel {
                            License(id) => Some(id),
                            _ => None,
                        },
                        |b, id| b.track_scroll(self.settings.license_scroll.entry(id).or_default()),
                    )
                    .min_h_0()
                    .p(s.p(18.))
                    .child(body),
            );
        if let Some(action) = accept {
            frame = frame.child(
                row()
                    .justify_end()
                    .flex_none()
                    .px(s.p(17.))
                    .pb(s.p(16.))
                    .gap(s.p(8.))
                    .child(
                        s.button("cancel", "", self.t("cancel"), Kind::Flat)
                            .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                    )
                    .child(
                        s.button("accept", "", self.t(action), Kind::Primary)
                            .min_w(s.p(80.))
                            .on_click(cx.listener(move |this, _, _, cx| this.accept(panel, cx))),
                    ),
            );
        }
        row()
            .id("dialog")
            .absolute()
            .size_full()
            .justify_center()
            .bg(black().opacity(0.38))
            .occlude()
            .child(frame.on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx))))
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
                    self.form.draft[key] = n.into();
                }
                if self.form.draft["basis"] == "none" {
                    self.form.draft["enabled"] = false.into();
                }
                self.prefs.values["autoPause"] = self.form.draft.take();
                self.save(cx);
            }
            Panel::Temperature if !self.connection.temp_on && !self.connection.temp_busy => {
                if self.form.draft == "external" {
                    let Some(port) = self
                        .value("tempPort", cx)
                        .parse::<u16>()
                        .ok()
                        .filter(|p| *p > 0)
                    else {
                        self.alert(self.t("enterValidPort"), cx);
                        return;
                    };
                    self.prefs.values["tempIp"] = self.value("tempIp", cx).into();
                    self.prefs.values["tempPort"] = port.into();
                }
                self.prefs.values["tempSource"] = self.form.draft.take();
                self.save(cx);
            }
            Panel::Display => {
                if !self.apply_display(cx) {
                    return;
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

const COLOR: [&str; 4] = ["voltageColor", "currentColor", "powerColor", "tempColor"];
const OPACITY: [&str; 4] = [
    "opacityVoltage",
    "opacityCurrent",
    "opacityPower",
    "opacityTemp",
];
const WIDTH: [&str; 4] = ["widthV", "widthA", "widthW", "widthT"];
const SHIFT: [&str; 4] = ["offsetV", "offsetA", "offsetW", "offsetT"];

impl Desktop {
    fn display_options(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.display_palette();
        let mut body = col().gap(s.p(11.)).child(
            row()
                .gap(s.p(16.))
                .flex_wrap()
                .child(self.flag("chartFillEnabled", "chartFillEnabled", cx))
                .child(self.flag("chartAutoLineWidth", "chartAutoLineWidth", cx))
                .child(self.flag("statsRange", "statsRange", cx)),
        );
        let narrow = self.size.width < 690.;
        let headings = [
            "RGB".to_owned(),
            format!("{} %", self.t("fillOpacity")),
            self.t("lineWidth"),
            format!("{} %", self.t("curveOffset")),
        ];
        let widths = [130., 103., 103., 111.];
        let mut options = col().gap(s.p(10.)).when(!narrow, |b| {
            b.child(
                row()
                    .gap(s.p(8.))
                    .child(s.label(self.t("display")).w(s.p(142.)).flex_none())
                    .children(headings.iter().zip(widths).map(|(heading, width)| {
                        s.label(heading.clone()).w(s.p(width)).flex_none()
                    })),
            )
        });
        for (i, key) in ["showVoltage", "showCurrent", "showPower", "showTemp"]
            .into_iter()
            .enumerate()
        {
            let color = s.colors[i].to_rgb();
            let hex = format!(
                "#{:02X}{:02X}{:02X}",
                (color.r * 255.).round() as u8,
                (color.g * 255.).round() as u8,
                (color.b * 255.).round() as u8
            );
            let width = self.form.draft["chartLineWidths"][SIGNALS[i]]
                .as_f64()
                .unwrap_or(1.5);
            let offset = self.form.draft["chartCurveNudge"][SIGNALS[i]]
                .as_f64()
                .unwrap_or(0.);
            let opacity = self.form.draft[OPACITY[i]].as_f64().unwrap_or(15.);
            let fields = [
                (COLOR[i], hex),
                (OPACITY[i], opacity.to_string()),
                (WIDTH[i], width.to_string()),
                (SHIFT[i], offset.to_string()),
            ];
            let cells =
                row()
                    .flex_wrap()
                    .gap(s.p(8.))
                    .children(
                        fields
                            .into_iter()
                            .enumerate()
                            .map(|(col_index, (key, value))| {
                                col()
                                    .gap(s.p(3.))
                                    .flex_none()
                                    .when(narrow, |b| b.child(s.label(headings[col_index].clone())))
                                    .child(self.field(
                                        key,
                                        value,
                                        "",
                                        if narrow { 127. } else { widths[col_index] },
                                        cx,
                                    ))
                            }),
                    );
            options = options.child(
                row()
                    .gap(s.p(8.))
                    .flex_wrap()
                    .when(narrow, |b| b.border_t_1().border_color(s.line).pt(s.p(8.)))
                    .child(
                        self.flag(key, LABELS[i], cx)
                            .w(s.p(142.))
                            .text_color(s.colors[i]),
                    )
                    .child(cells),
            );
        }
        body = body
            .child(options)
            .child(self.flag("showDpDn", "showDpDn", cx))
            .child(self.flag("showCc", "showCc", cx))
            .child(s.label(self.t("curveOffsetHint")));
        body.child(
            s.button(
                "defaultColors",
                "arrow-clockwise",
                self.t("reset"),
                Kind::Flat,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let defaults = Preferences::default();
                for key in ["channelColors", "chartLineWidths", "chartCurveNudge"]
                    .into_iter()
                    .chain(OPACITY)
                {
                    this.form.draft[key] = defaults.values[key].clone();
                }
                this.clear_dialog_fields();
                cx.notify();
            })),
        )
    }

    fn display_palette(&self) -> Skin {
        let prefs = Preferences {
            values: self.form.draft.clone(),
            locale: self.prefs.locale,
        };
        Skin::palette(&prefs, self.skin.dark)
    }

    fn apply_display(&mut self, cx: &mut Context<Self>) -> bool {
        let mut values = self.form.draft.clone();
        let palette = self.display_palette();
        for i in 0..4 {
            let color = self.value(COLOR[i], cx);
            if color.len() != 7
                || !color.starts_with('#')
                || !color[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                self.alert(
                    self.t("operationFailed").replace("{detail}", "RGB #RRGGBB"),
                    cx,
                );
                return false;
            }
            let Some(opacity) = self.numeric(OPACITY[i], 0., 100., cx) else {
                return false;
            };
            let Some(width) = self.numeric(WIDTH[i], 0.5, 6., cx) else {
                return false;
            };
            let Some(offset) = self.numeric(SHIFT[i], -35., 35., cx) else {
                return false;
            };
            let previous = palette.colors[i].to_rgb();
            let hex = format!(
                "#{:02X}{:02X}{:02X}",
                (previous.r * 255.).round() as u8,
                (previous.g * 255.).round() as u8,
                (previous.b * 255.).round() as u8
            );
            if !hex.eq_ignore_ascii_case(&color) {
                values["channelColors"][SIGNALS[i]] = color.into();
            }
            values[OPACITY[i]] = opacity.into();
            values["chartLineWidths"][SIGNALS[i]] = width.into();
            values["chartCurveNudge"][SIGNALS[i]] = offset.into();
        }
        for key in [
            "chartFillEnabled",
            "chartAutoLineWidth",
            "statsRange",
            "showVoltage",
            "showCurrent",
            "showPower",
            "showTemp",
            "showDpDn",
            "showCc",
            "channelColors",
            "chartLineWidths",
            "chartCurveNudge",
        ]
        .into_iter()
        .chain(OPACITY)
        {
            self.prefs.values[key] = values[key].take();
        }
        self.update_range_stats(cx);
        self.save(cx);
        true
    }
}
