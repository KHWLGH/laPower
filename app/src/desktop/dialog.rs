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
    draft: Value,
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
        self.menu = None;
        self.form.anchor = None;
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
    ) -> Div {
        use Panel::*;
        let s = self.skin;
        let (title, width): (&str, f32) = match panel {
            Info => ("deviceInfo", 375.),
            Csv => ("exportOptions", 305.),
            Display => ("displayChannels", 700.),
            PdOptions => ("pdAnalysis", 300.),
            AutoPause => ("autoPauseSettings", 326.),
            Temperature => ("temperatureSettings", 362.),
            Marker(_, add) => (
                if add {
                    "addMarkerTitle"
                } else {
                    "renameMarker"
                },
                420.,
            ),
            Markers => ("markerList", 410.),
            Clear(_) => ("confirmReset", 440.),
            Import(pd) => (if pd { "pdImportTitle" } else { "importCsv" }, 480.),
            Recovery => ("recover", 550.),
            DeleteRecovery(_) => ("delete", 410.),
            Exit | UnsavedExit => ("confirmExit", 380.),
            Report => ("videoExportTitle", 580.),
            ProtocolReport => ("protocolReportTitle", 540.),
            Scan(full) => (if full { "fullScan" } else { "scan" }, 480.),
            Shortcut(_) => ("shortcuts", 420.),
            Font(_) => ("fontSearch", 352.),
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
                            row().justify_between().child(s.label(name)).child(
                                div()
                                    .font_family(self.mono())
                                    .font_features(tabular_features())
                                    .child(value),
                            ),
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
            PdOptions => body = self.pd_options(true, cx),
            Csv => {
                for (key, label) in [
                    ("withTemp", "exportIncludeTemperature"),
                    ("withDeviceInfo", "exportIncludeDevice"),
                    ("withMarkers", "exportIncludeMarkers"),
                ] {
                    let on = self.prefs.values["csvExportOptions"][key] == true;
                    body = body.child(
                        s.toggle(key, self.t(label), on)
                            .reveal_on_tab(&self.form.scroll)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prefs.values["csvExportOptions"][key] = (!on).into();
                                this.save(cx);
                            })),
                    );
                }
                if !self.prefs.flag("pdFollowRecording") {
                    body = body.child(s.label(self.t("exportBothUnlinked")));
                }
                let ready = !self.files.busy
                    && !self.files.importing
                    && !self.data.is_empty()
                    && self.pd.count() > 0;
                body = body.child(
                    s.button(
                        "both",
                        "arrow-export",
                        self.t("exportBoth"),
                        enabled(ready, Kind::Plain),
                    )
                    .reveal_on_tab(&self.form.scroll)
                    .when(ready, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| this.export_data(false, true, cx)))
                    })
                    .when(!ready, |b| b.tooltip(tip(self.t("exportBothMissing")))),
                );
            }
            Display => {
                body = self.display_options(cx);
                accept = Some("apply");
            }
            AutoPause => {
                let ap = self.form.draft.clone();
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
                        .child(self.t("condition"))
                        .child(
                            self.select_button("basis", self.t(label), true)
                                .w(s.p(165.))
                                .on_popup(cx, move |this, anchor, cx| {
                                    let items = CONDITIONS.map(|(_, name, _)| this.t(name));
                                    this.show_menu(
                                        "basis",
                                        anchor,
                                        items,
                                        Some(selected),
                                        cx,
                                        |this, i, _| {
                                            this.form.draft["basis"] = CONDITIONS[i].0.into();
                                        },
                                    );
                                }),
                        ),
                );
                for (key, label, suffix) in [
                    ("condition", "threshold", unit),
                    ("duration", "holdDuration", "s"),
                ] {
                    body = body.child(
                        row()
                            .reveal_on_tab(&self.form.scroll)
                            .justify_between()
                            .child(self.t(label))
                            .child(
                                row()
                                    .gap(s.p(7.))
                                    .child(self.field(
                                        key,
                                        ap[key].as_f64().unwrap_or_default().to_string(),
                                        "",
                                        138.,
                                        cx,
                                    ))
                                    .child(s.label(suffix).w(s.p(20.))),
                            ),
                    );
                }
                accept = Some("apply");
            }
            Temperature => {
                let device = self.form.draft == "device";
                let editable = !self.connection.temp_on && !self.connection.temp_busy;
                let source = self
                    .select_button(
                        "tempSource",
                        self.t(if device { "deviceTemp" } else { "externalTemp" }),
                        editable,
                    )
                    .w(s.p(200.))
                    .when(editable, |b| {
                        b.on_popup(cx, move |this, anchor, cx| {
                            let items = [this.t("deviceTemp"), this.t("externalTemp")];
                            this.show_menu(
                                "tempSource",
                                anchor,
                                items,
                                Some(usize::from(!device)),
                                cx,
                                |this, i, _| {
                                    this.form.draft =
                                        if i == 0 { "device" } else { "external" }.into();
                                },
                            );
                        })
                    });
                body = body.child(
                    row()
                        .reveal_on_tab(&self.form.scroll)
                        .justify_between()
                        .child(self.t("source"))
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
                        let line = row()
                            .reveal_on_tab(&self.form.scroll)
                            .justify_between()
                            .child(label);
                        body = body.child(if editable {
                            line.child(self.field(key, initial, "", 200., cx))
                        } else {
                            line.child(initial)
                        });
                    }
                }
                body = body.child(s.label(self.t(if device {
                    "temperatureDeviceHint"
                } else {
                    "temperatureExternalHint"
                })));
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
                            .reveal_on_tab(&self.form.scroll)
                            .gap(s.p(8.))
                            .child(
                                s.label(time)
                                    .font_family(self.mono())
                                    .font_features(tabular_features()),
                            )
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
        let popup = self.form.anchor.is_some();
        let font = matches!(panel, Font(_));
        let max_height = self
            .form
            .anchor
            .map(|anchor| self.popup_height(anchor))
            .unwrap_or_else(|| s.p(self.size.height - 32.));
        let mut frame = col()
            .id(("panel", self.form.id))
            .tab_group()
            .track_focus(&self.dialog_focus)
            .w(s.p(width.min(self.size.width - 24.)))
            .max_h(max_height)
            .bg(s.raised)
            .border_1()
            .border_color(s.line_strong)
            .rounded(s.p(if popup { 8. } else { 10. }))
            .shadow_lg()
            .occlude()
            .when(popup, |frame| {
                frame.child(measure_bounds(self.form.bounds.clone()))
            })
            .when(!font, |frame| {
                frame.child(
                    row()
                        .h(s.p(if self.size.height < 440. {
                            34.
                        } else if popup {
                            38.
                        } else {
                            44.
                        }))
                        .flex_none()
                        .justify_between()
                        .pl(s.p(14.))
                        .pr(s.p(8.))
                        .border_b_1()
                        .border_color(s.line)
                        .child(s.heading(self.t(title)).text_size(s.p(if popup {
                            13.
                        } else {
                            14.5
                        })))
                        .child(
                            s.button("dismiss", "dismiss", "", Kind::Flat)
                                .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                        ),
                )
            })
            .child(
                div()
                    .id(("dialog-content", self.form.id))
                    .overflow_y_scroll()
                    .track_scroll(&self.form.scroll)
                    .min_h_0()
                    .px(s.p(if font {
                        8.
                    } else if popup {
                        13.
                    } else {
                        16.
                    }))
                    .py(s.p(if font || self.size.height < 440. {
                        8.
                    } else if popup {
                        12.
                    } else {
                        16.
                    }))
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
                    .when(panel == Display, |b| {
                        b.child(
                            s.button(
                                "defaultColors",
                                "arrow-clockwise",
                                self.t("reset"),
                                Kind::Flat,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.reset_display(cx))),
                        )
                        .child(spacer())
                    })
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
        if let Some(anchor) = self.form.anchor {
            return menu::popup(anchor, self, frame, menu::PopupKind::Form, cx);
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

pub(super) const COLOR: [&str; 4] = ["voltageColor", "currentColor", "powerColor", "tempColor"];
const OPACITY: [&str; 4] = [
    "opacityVoltage",
    "opacityCurrent",
    "opacityPower",
    "opacityTemp",
];
const WIDTH: [&str; 4] = ["widthV", "widthA", "widthW", "widthT"];
const SHIFT: [&str; 4] = ["offsetV", "offsetA", "offsetW", "offsetT"];

impl Desktop {
    fn reset_display(&mut self, cx: &mut Context<Self>) {
        let defaults = Preferences::default();
        for key in ["channelColors", "chartLineWidths", "chartCurveNudge"]
            .into_iter()
            .chain(OPACITY)
        {
            self.form.draft[key] = defaults.values[key].clone();
        }
        self.clear_dialog_fields();
        cx.notify();
    }

    fn color_picker(&mut self, key: &'static str, anchor: Bounds<Pixels>, cx: &mut Context<Self>) {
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
        let selected = self.value(key, cx);
        let current = colors
            .iter()
            .position(|&color| color_hex(color).eq_ignore_ascii_case(&selected));
        self.show_menu(
            key,
            anchor,
            colors.clone(),
            current,
            cx,
            move |this, i, cx| {
                this.fill_field(key, color_hex(colors[i]), cx);
            },
        );
    }

    fn display_options(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.display_palette();
        let narrow = self.size.width < 722.;
        let fill = self.form.draft["chartFillEnabled"] == true;
        let headings = [
            self.t("display"),
            "RGB".to_owned(),
            format!("{} %", self.t("fillOpacity")),
            format!("{} (px)", self.t("lineWidth")),
            format!("{} %", self.t("curveOffset")),
        ];
        let widths = [146., 150., 103., 121., 112.];
        let mut options =
            col().gap(s.p(10.)).when(!narrow, |b| {
                b.child(
                    row().gap(s.p(8.)).children(headings.iter().zip(widths).map(
                        |(heading, width)| s.label(heading.clone()).w(s.p(width)).flex_none(),
                    )),
                )
            });
        for (i, key) in ["showVoltage", "showCurrent", "showPower", "showTemp"]
            .into_iter()
            .enumerate()
        {
            let color_key = COLOR[i];
            let field = self.field(
                color_key,
                color_hex(s.colors[i]),
                "#RRGGBB",
                widths[1] - 40.,
                cx,
            );
            let color = parse_color(&self.value(color_key, cx));
            let picker = s
                .button(("swatch", i), "", "", Kind::Plain)
                .w(s.p(34.))
                .px(s.p(5.))
                .tooltip(tip(self.t(color_key)))
                .when(color.is_none(), |b| b.border_color(s.danger))
                .child(
                    div()
                        .size(s.p(18.))
                        .rounded(s.p(4.))
                        .bg(color.unwrap_or(s.colors[i])),
                )
                .on_popup(cx, move |this, anchor, cx| {
                    this.color_picker(color_key, anchor, cx)
                });
            let width = self.form.draft["chartLineWidths"][SIGNALS[i]]
                .as_f64()
                .unwrap_or(1.5);
            let offset = self.form.draft["chartCurveNudge"][SIGNALS[i]]
                .as_f64()
                .unwrap_or(0.);
            let opacity = self.form.draft[OPACITY[i]].as_f64().unwrap_or(15.);
            let values = [(OPACITY[i], opacity), (WIDTH[i], width), (SHIFT[i], offset)];
            let mut cells = row()
                .reveal_on_tab(&self.form.scroll)
                .gap(s.p(8.))
                .flex_none();
            for (index, (key, value)) in values.into_iter().enumerate() {
                let field = self.field(key, value.to_string(), "", widths[index + 2], cx);
                let cell = col()
                    .gap(s.p(4.))
                    .when(narrow, |b| b.child(s.label(headings[index + 2].clone())));
                cells = cells.child(if index == 0 && !fill {
                    cell.child(
                        s.button(("opacity", i), "", opacity.to_string(), Kind::Disabled)
                            .justify_start()
                            .w(s.p(widths[2]))
                            .bg(s.panel),
                    )
                } else {
                    cell.child(field)
                });
            }
            options = options.child(
                row()
                    .gap(s.p(8.))
                    .flex_wrap()
                    .when(narrow, |b| b.border_t_1().border_color(s.grid).pt(s.p(10.)))
                    .child(
                        self.flag(key, LABELS[i], cx)
                            .w(s.p(widths[0]))
                            .reveal_on_tab(&self.form.scroll),
                    )
                    .child(
                        row()
                            .reveal_on_tab(&self.form.scroll)
                            .gap(s.p(6.))
                            .child(picker)
                            .child(field),
                    )
                    .child(cells),
            );
        }
        col()
            .gap(s.p(13.))
            .child(
                row()
                    .reveal_on_tab(&self.form.scroll)
                    .gap(s.p(16.))
                    .flex_wrap()
                    .child(self.flag("chartFillEnabled", "chartFillEnabled", cx))
                    .child(self.flag("chartAutoLineWidth", "chartAutoLineWidth", cx))
                    .child(self.flag("statsRange", "statsRange", cx)),
            )
            .child(options)
            .child(s.label(self.t("curveOffsetHint")))
            .child(
                col()
                    .reveal_on_tab(&self.form.scroll)
                    .border_t_1()
                    .border_color(s.grid)
                    .pt(s.p(9.))
                    .gap(s.p(5.))
                    .child(self.flag("showDpDn", "showDpDn", cx))
                    .child(self.flag("showCc", "showCc", cx)),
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
            if parse_color(&color).is_none() {
                self.alert(
                    self.t("operationFailed").replace("{detail}", "RGB #RRGGBB"),
                    cx,
                );
                return false;
            }
            if values["chartFillEnabled"] == true {
                let Some(opacity) = self.numeric(OPACITY[i], 0., 100., cx) else {
                    return false;
                };
                values[OPACITY[i]] = opacity.into();
            }
            let Some(width) = self.numeric(WIDTH[i], 0.5, 6., cx) else {
                return false;
            };
            let Some(offset) = self.numeric(SHIFT[i], -35., 35., cx) else {
                return false;
            };
            let hex = color_hex(palette.colors[i]);
            if !hex.eq_ignore_ascii_case(&color) {
                values["channelColors"][SIGNALS[i]] = color.into();
            }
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
