// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;

fn voltages(mode: &str) -> &'static [&'static str] {
    if mode == "qc" {
        &["5V", "9V", "12V", "20V"]
    } else {
        &["5V", "9V", "12V"]
    }
}

impl Desktop {
    fn options_for(&self, key: &str) -> (Vec<String>, usize) {
        let p = &self.protocol;
        let config = self.config();
        match key {
            "protocol" => (
                PROTOCOLS.iter().map(|(_, v)| v.to_string()).collect(),
                p.selected,
            ),
            "pdType" => (
                vec![
                    self.t("automatic"),
                    "PD 3.0".into(),
                    "PD 3.1".into(),
                    self.t("privatePps"),
                ],
                config.pd_type as usize,
            ),
            "emulation" => (
                ["emOff", "em20", "em50", "emLa"].map(|k| self.t(k)).into(),
                config.em as usize,
            ),
            "sink" => (vec!["3A PPS".into(), "5A PPS".into()], config.sink as usize),
            "voltage" => (
                voltages(p.mode()).iter().map(|s| s.to_string()).collect(),
                p.fixed,
            ),
            "triggerHistoryStatusFilter" => (STATUSES.map(|s| self.t(s)).into(), p.status),
            _ => {
                let mut labels = vec![self.t("triggerHistoryCommandFilter")];
                for entry in &p.history {
                    if !labels.contains(&entry.kind) {
                        labels.push(entry.kind.clone());
                    }
                }
                let index = labels
                    .iter()
                    .position(|l| *l == p.command_filter)
                    .unwrap_or_default();
                (labels, index)
            }
        }
    }

    pub(super) fn select_protocol_option(
        &self,
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let s = self.skin;
        let (items, index) = self.options_for(key);
        let unlocked = key.starts_with("triggerHistory") || self.protocol.running.is_none();
        let label = if key == "emulation" {
            items[index]
                .rsplit([':', '：'])
                .next()
                .unwrap()
                .trim()
                .to_owned()
        } else {
            items[index].clone()
        };
        s.button(key, "", label, enabled(unlocked, Kind::Plain))
            .child(s.icon("chevron-down", 12.))
            .tooltip(shell::tip(if key == "emulation" {
                items[index].clone()
            } else {
                self.t(key)
            }))
            .when(unlocked, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| this.open(Panel::Choice(key), cx)))
            })
    }

    pub(in crate::desktop) fn protocol_choices(
        &self,
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        let (items, selected) = self.options_for(key);
        col()
            .gap(s.p(4.))
            .children(items.into_iter().enumerate().map(|(i, label)| {
                s.button(("choice", i), "", label.clone(), active(i == selected))
                    .justify_start()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match key {
                            "protocol" => this.protocol.id_for(PROTOCOLS[i].0),
                            "voltage" => this.protocol.fixed = i,
                            "triggerHistoryStatusFilter" => this.protocol.status = i,
                            "triggerHistoryCommandFilter" => {
                                this.protocol.command_filter =
                                    if i == 0 { String::new() } else { label.clone() }
                            }
                            _ => {
                                let name = match key {
                                    "pdType" => "pdType",
                                    "emulation" => "em",
                                    _ => "sink",
                                };
                                this.prefs.values["km003cPdm"][name] = i.into();
                                this.save(cx);
                            }
                        }
                        this.dismiss(cx);
                    }))
            }))
    }

    fn command_button(
        &self,
        key: &'static str,
        command: Command,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ready = self.control_ready(!matches!(
            command,
            Command::PdmOpen { .. } | Command::PdmClose
        ));
        let label = if key == "closePdm" { "close" } else { key };
        let hint = match key {
            "open" => "openPdm",
            "apply" => "applyPdm",
            _ => key,
        };
        self.skin
            .button(key, "", self.t(label), enabled(ready, Kind::Plain))
            .tooltip(shell::tip(self.t(hint)))
            .when(ready, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| this.command(command.clone(), cx)))
            })
    }

    fn protocol_toolbar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let config = self.config();
        let busy = self.protocol.running.is_some();
        let pdm = self.protocol.pdm;
        let mut bar = s
            .toolbar()
            .id("protocol-controls")
            .flex_wrap()
            .child(s.dot(if pdm { s.good } else { s.muted }))
            .child(div().whitespace_nowrap().child(self.t(if pdm {
                "pdmOpen"
            } else {
                "pdmClosed"
            })))
            .child(s.rule());
        for key in ["pdType", "emulation", "sink"] {
            if self.size.width >= 1220. && key != "pdType" {
                bar = bar.child(s.label(self.t(key)).whitespace_nowrap());
            }
            bar = bar.child(self.select_protocol_option(key, cx));
        }
        bar = bar
            .child(self.command_button(
                "open",
                Command::PdmOpen {
                    config: Some(config.clone()),
                },
                cx,
            ))
            .child(self.command_button("closePdm", Command::PdmClose, cx))
            .child(self.command_button(
                "apply",
                Command::PdmSet {
                    pd_type: config.pd_type,
                    em: config.em,
                    sink: config.sink,
                },
                cx,
            ))
            .child(spacer());
        if busy {
            bar = bar.child(
                s.button("cancel", "dismiss", self.t("cancel"), Kind::Danger)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_command(cx))),
            );
        }
        let live = self.live.unwrap_or([f64::NAN; 8]);
        let mut measurements = row().flex_none().gap(s.p(4.));
        for i in 0..3 {
            let text = if live[i].is_finite() {
                format!("{:.3}", live[i])
            } else {
                "—".into()
            };
            measurements = measurements.child(
                row()
                    .gap(s.p(5.))
                    .px(s.p(8.))
                    .flex_none()
                    .h(s.p(27.))
                    .bg(s.bg)
                    .child(
                        div()
                            .font_family(self.mono())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text),
                    )
                    .child(div().text_color(s.colors[i]).child(UNITS[i])),
            );
        }
        bar.child(measurements)
    }

    fn protocol_tabs(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut tabs = row().gap(s.p(5.)).flex_none().flex_wrap();
        for (detection, key) in [
            (true, "triggerModeDetection"),
            (false, "triggerModeTrigger"),
        ] {
            tabs = tabs.child(
                s.button(
                    key,
                    "",
                    self.t(key),
                    active(detection == self.protocol.detection),
                )
                .min_w(s.p(89.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.protocol.detection = detection;
                    cx.notify();
                })),
            );
        }
        let key = match &self.protocol.context.applied_pdm {
            Some(config) if *config == self.config() => "triggerConfigApplied",
            Some(_) => "triggerConfigPending",
            None => "triggerConfigUnknown",
        };
        let firmware = self
            .protocol
            .context
            .firmware_version
            .clone()
            .unwrap_or_else(|| self.t("unknown"));
        tabs.child(spacer()).child(s.label(format!(
            "{}    ·    {}  {firmware}",
            self.t(key),
            self.t("triggerFirmware")
        )))
    }

    fn value_box(
        &mut self,
        id: &'static str,
        label: &str,
        initial: u32,
        unit: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        col().gap(s.p(6.)).child(s.label(self.t(label))).child(
            row()
                .gap(s.p(5.))
                .child(self.field(
                    id,
                    initial.to_string(),
                    "",
                    if self.size.width < 1100. { 81. } else { 116. },
                    cx,
                ))
                .child(s.label(unit)),
        )
    }

    fn trigger_form(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mode = self.protocol.mode();
        let ready = self.control_ready(true);
        let mut form = div().flex().items_end().gap(s.p(12.)).flex_wrap().child(
            col()
                .gap(s.p(6.))
                .child(s.label(self.t("protocol")))
                .child(self.select_protocol_option("protocol", cx)),
        );
        if matches!(mode, "pd" | "ufcs") {
            let key = if mode == "pd" {
                "pdoPosition"
            } else {
                "requestPosition"
            };
            form = form.child(self.value_box(
                "position",
                key,
                u32::from(self.protocol.position),
                "",
                cx,
            ));
        }
        let fixed = self
            .value("position", cx)
            .parse::<u8>()
            .ok()
            .and_then(|pos| self.protocol.fixed_pdo(pos));
        if matches!(mode, "qc" | "fcp" | "afc" | "sfcp") {
            form = form.child(
                col()
                    .gap(s.p(6.))
                    .child(s.label(self.t("voltage")))
                    .child(self.select_protocol_option("voltage", cx)),
            );
        } else if let Some(pdo) = fixed.filter(|_| mode == "pd") {
            form = form.child(
                col().gap(s.p(6.)).child(s.label(self.t("voltage"))).child(
                    s.button(
                        "fixed-voltage",
                        "",
                        format!("{} mV", pdo.volt_max_mv),
                        Kind::Disabled,
                    )
                    .tooltip(shell::tip(self.t("triggerFixedVoltage"))),
                ),
            );
        } else if matches!(mode, "pd" | "ufcs" | "qc3" | "scp" | "vfcp") {
            form =
                form.child(self.value_box("voltage", "voltage", self.protocol.voltage, "mV", cx));
        }
        if matches!(mode, "pd" | "ufcs" | "scp" | "vfcp") {
            form =
                form.child(self.value_box("current", "current", self.protocol.current, "mA", cx));
        }
        if mode == "qc3" {
            for steps in [-1, 1] {
                form = form.child(
                    s.button(
                        format!("step{steps}"),
                        "",
                        if steps > 0 { "+200 mV" } else { "−200 mV" },
                        enabled(ready, Kind::Plain),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.command(Command::Qc3Adjust { steps }, cx)
                    })),
                );
            }
        }
        form = form.child(spacer()).child(
            s.button(
                "trigger",
                "flash",
                self.t("trigger"),
                enabled(ready, Kind::Primary),
            )
            .when(ready, |b| {
                b.on_click(
                    cx.listener(|this, _, _, cx| match this.request_command(cx) {
                        Ok(cmd) => this.command(cmd, cx),
                        Err(e) => this.alert(e, cx),
                    }),
                )
            }),
        );
        col()
            .gap(s.p(16.))
            .flex_none()
            .child(
                row()
                    .gap(s.p(6.))
                    .child(s.heading(self.t("voltageTrigger")))
                    .child(spacer())
                    .child(self.command_button("readPdo", Command::PdPdo, cx))
                    .child(self.command_button("protocolReset", Command::Reset, cx)),
            )
            .child(form)
            .child(self.pdo_table(cx))
            .child(
                s.button(
                    "advanced",
                    if self.protocol.advanced {
                        "chevron-down"
                    } else {
                        "arrow-right"
                    },
                    self.t("advanced"),
                    Kind::Flat,
                )
                .justify_start()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.protocol.advanced = !this.protocol.advanced;
                    cx.notify();
                })),
            )
            .when(self.protocol.advanced, |page| {
                page.child(self.advanced_commands(cx))
            })
    }

    fn pdo_table(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut table = col().gap(s.p(6.)).flex_none().child(
            row()
                .gap(s.p(13.))
                .child(s.heading(self.t("pdoList")))
                .child(s.label(self.t("pdoClick"))),
        );
        if self.protocol.pdos.is_empty() {
            return table.child(
                row()
                    .justify_center()
                    .h(s.p(108.))
                    .border_1()
                    .border_color(s.line)
                    .bg(s.panel)
                    .child(s.label(self.t("triggerPdoEmpty"))),
            );
        }
        for (index, pdo) in self.protocol.pdos.iter().enumerate() {
            let voltage = detection::range(pdo.volt_min_mv, pdo.volt_max_mv);
            let current = pdo
                .cur_ma
                .map(|n| format!("{:.2} A", n as f64 / 1000.))
                .unwrap_or_else(|| "—".into());
            table = table.child(
                row()
                    .id(("pdo", index))
                    .h(s.p(31.))
                    .gap(s.p(12.))
                    .px(s.p(12.))
                    .bg(s.panel)
                    .font_family(self.mono())
                    .hover(move |b| b.bg(s.hover))
                    .cursor_pointer()
                    .child(
                        div()
                            .w(s.p(40.))
                            .text_color(s.hot)
                            .child(format!("#{}", pdo.position)),
                    )
                    .child(
                        div().w(s.p(115.)).child(
                            detection::pdo_kind(&pdo.kind)
                                .unwrap_or(&pdo.kind)
                                .to_owned(),
                        ),
                    )
                    .child(voltage)
                    .child(spacer())
                    .child(current)
                    .when(self.protocol.running.is_none(), |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| this.fill_pdo(index, cx)))
                    }),
            );
        }
        table
    }

    fn advanced_commands(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut page = col().gap(s.p(9.)).flex_none();
        for (id, key, initial) in [
            ("pdCmd", "sendPdCmd", "7"),
            ("payload", "sendPdData", ""),
            ("ufcsCmd", "sendUfcs", "6"),
            ("command", "sendCommand", ""),
        ] {
            let placeholder = match id {
                "command" => self.t("customPlaceholder"),
                "payload" => self.t("triggerPdDataHex"),
                _ => String::new(),
            };
            let ready = self.control_ready(id != "command");
            let mut line = row()
                .gap(s.p(7.))
                .flex_wrap()
                .child(self.field(
                    id,
                    initial,
                    placeholder,
                    if initial.is_empty() { 270. } else { 120. },
                    cx,
                ))
                .child(
                    s.button(key, "", self.t(key), enabled(ready, Kind::Plain))
                        .when(ready, |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                let text = this.value(id, cx);
                                let command = match id {
                                    "pdCmd" => text
                                        .parse()
                                        .map(|cmd| Command::PdCmd { cmd })
                                        .map_err(|_| "triggerPdCmdRange"),
                                    "ufcsCmd" => text
                                        .parse()
                                        .map(|cmd| Command::UfcsCmd { cmd })
                                        .map_err(|_| "triggerUfcsCmdNonnegative"),
                                    "payload" => km003c::trigger::prepare_pd_data(&text)
                                        .map(|(hex, extended)| {
                                            if extended {
                                                this.alert(this.t("triggerExtendedUnverified"), cx);
                                            }
                                            Command::PdData { hex }
                                        })
                                        .map_err(|_| "triggerPdDataInvalid"),
                                    "command" if !text.is_empty() => {
                                        Ok(Command::Raw { command: text })
                                    }
                                    _ => return,
                                };
                                match command {
                                    Ok(cmd) => this.command(cmd, cx),
                                    Err(key) => this.alert(this.t(key), cx),
                                }
                            }))
                        }),
                );
            if id == "pdCmd" {
                line = line.child(self.command_button(
                    "Get_Source_Cap",
                    Command::PdCmd { cmd: 7 },
                    cx,
                ));
            }
            if id == "ufcsCmd" {
                line = line.child(self.command_button(
                    "readUfcs",
                    Command::Ufcs {
                        req: self.value("position", cx).parse().unwrap_or(1),
                        volt_mv: None,
                        cur_ma: None,
                    },
                    cx,
                ));
            }
            page = page.child(line);
        }
        page
    }

    pub(in crate::desktop) fn protocol_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let banner = if !self.connection.connected() {
            Some("triggerAvailableBanner")
        } else if !self.connection.controls() {
            Some("triggerUnsupportedBanner")
        } else if !self.protocol.pdm {
            Some("triggerNeedPdmBanner")
        } else {
            None
        };
        let narrow = self.size.width < 735.;
        let mut left = col()
            .id("control-panel")
            .min_w_0()
            .when(!narrow, |b| b.flex_1().h_full().overflow_y_scroll())
            .px(s.p(18.))
            .py(s.p(14.))
            .gap(s.p(16.))
            .bg(s.raised)
            .child(self.protocol_tabs(cx));
        if let Some(key) = banner {
            left = left.child(
                row()
                    .flex_none()
                    .gap(s.p(8.))
                    .px(s.p(12.))
                    .py(s.p(10.))
                    .bg(s.bg)
                    .child(s.icon("info", 17.).text_color(s.hot))
                    .child(s.label(self.t(key))),
            );
        }
        left = left.child(if self.protocol.detection {
            self.detection_view(cx)
        } else {
            self.trigger_form(cx)
        });
        if narrow {
            return col()
                .flex_1()
                .min_h_0()
                .child(self.protocol_toolbar(cx))
                .child(
                    col()
                        .id("protocol-stack")
                        .min_h_0()
                        .flex_1()
                        .overflow_y_scroll()
                        .gap(s.p(5.))
                        .child(left.flex_none())
                        .child(
                            div()
                                .w_full()
                                .flex_none()
                                .h(s.p(390.))
                                .child(self.history_view(cx)),
                        ),
                );
        }
        col()
            .flex_1()
            .min_h_0()
            .child(self.protocol_toolbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(s.p(5.))
                    .child(left)
                    .child(
                        div()
                            .flex_none()
                            .h_full()
                            .w(relative(0.32))
                            .min_w(s.p(256.))
                            .child(self.history_view(cx)),
                    ),
            )
    }
}
