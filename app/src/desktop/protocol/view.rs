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
        let filter = key.starts_with("triggerHistory");
        self.select_button(key, label, unlocked)
            .min_w(self.skin.p(match key {
                "protocol" => 106.,
                "pdType" => 94.,
                "triggerHistoryCommandFilter" | "triggerHistoryStatusFilter" => 0.,
                _ => 90.,
            }))
            .when(filter, |b| {
                b.flex_1().gap(self.skin.p(4.)).px(self.skin.p(8.))
            })
            .tooltip(shell::tip(if key == "emulation" {
                items[index].clone()
            } else {
                self.t(key)
            }))
            .when(unlocked, |b| {
                b.on_popup(cx, move |this, anchor, cx| {
                    let (items, selected) = this.options_for(key);
                    let labels = items.clone();
                    this.show_menu(
                        key,
                        anchor,
                        items,
                        Some(selected),
                        cx,
                        move |this, i, cx| {
                            if i == selected {
                                return;
                            }
                            match key {
                                "protocol" => this.protocol.id_for(PROTOCOLS[i].0),
                                "voltage" => this.protocol.fixed = i,
                                "triggerHistoryStatusFilter" => this.protocol.status = i,
                                "triggerHistoryCommandFilter" => {
                                    this.protocol.command_filter = if i == 0 {
                                        String::new()
                                    } else {
                                        labels[i].clone()
                                    };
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
                        },
                    );
                })
            })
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
            .when(!ready, |b| {
                b.bg(self.skin.panel).border_color(self.skin.grid)
            })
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
        let tiny = self.size.width < 650.;
        let status = if pdm { s.good } else { s.muted };
        let mut bar = s
            .toolbar()
            .id("protocol-controls")
            .flex_wrap()
            .when(tiny, |b| b.px(s.p(7.)).gap(s.p(4.)))
            .child(
                row()
                    .flex_none()
                    .gap(s.p(6.))
                    .px(s.p(9.))
                    .h(s.p(28.))
                    .rounded(s.p(7.))
                    .text_color(status)
                    .bg(status.opacity(0.1))
                    .child(s.dot(status))
                    .child(self.t(if pdm { "pdmOpen" } else { "pdmClosed" })),
            )
            .when(!tiny, |b| b.child(s.rule()));
        let labels = self.size.width
            >= if self.prefs.locale == "en" {
                1320.
            } else {
                1210.
            };
        for key in ["pdType", "emulation", "sink"] {
            let choice = self.select_protocol_option(key, cx);
            if labels && key != "pdType" {
                bar = bar.child(
                    row()
                        .gap(s.p(7.))
                        .ml(s.p(4.))
                        .flex_none()
                        .child(s.label(self.t(key)))
                        .child(choice),
                );
            } else {
                bar = bar.child(choice);
            }
        }
        bar = bar
            .when(!tiny, |b| b.child(s.rule()))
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
        let mini = self.size.width < 970.;
        let mut measurements = row().flex_none().gap(s.p(if mini { 3. } else { 6. }));
        for i in 0..3 {
            let text = if live[i].is_finite() {
                format!("{:.3}", live[i])
            } else {
                "—".into()
            };
            measurements = measurements.child(
                row()
                    .gap(s.p(if mini { 3. } else { 5. }))
                    .px(s.p(if mini { 5. } else { 10. }))
                    .flex_none()
                    .h(s.p(29.))
                    .text_size(s.p(if mini { 12. } else { 13. }))
                    .rounded(s.p(7.))
                    .bg(s.colors[i].opacity(0.09))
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
        let mut tabs = s
            .segments()
            .flex_none()
            .reveal_on_tab(&self.protocol.controls_scroll);
        for (detection, key) in [
            (true, "triggerModeDetection"),
            (false, "triggerModeTrigger"),
        ] {
            tabs = tabs.child(
                s.segment(key, self.t(key), detection == self.protocol.detection)
                    .min_w(s.p(89.))
                    .h(s.p(29.))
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
        row()
            .gap(s.p(9.))
            .flex_wrap()
            .flex_none()
            .pb(s.p(14.))
            .border_b_1()
            .border_color(s.grid)
            .child(tabs)
            .child(spacer())
            .child(
                row()
                    .flex_wrap()
                    .gap(s.p(9.))
                    .child(s.badge(
                        self.t(key),
                        match key {
                            "triggerConfigApplied" => s.good,
                            "triggerConfigPending" => s.hot,
                            _ => s.muted,
                        },
                    ))
                    .child(s.label(format!("{}  {firmware}", self.t("triggerFirmware")))),
            )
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
                    if self.size.width < 1100. { 78. } else { 110. },
                    cx,
                ))
                .when(!unit.is_empty(), |b| b.child(s.label(unit))),
        )
    }

    fn trigger_form(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mode = self.protocol.mode();
        let ready = self.control_ready(true);
        let mut form = div()
            .flex()
            .items_end()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .gap(s.p(if self.size.width < 1100. { 8. } else { 15. }))
            .flex_wrap()
            .child(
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
                    .min_w(s.p(if self.size.width < 1100. { 91. } else { 125. }))
                    .justify_start()
                    .text_color(s.muted)
                    .bg(s.panel)
                    .border_color(s.grid)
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
                    .when(ready, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.command(Command::Qc3Adjust { steps }, cx)
                        }))
                    }),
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
            .min_w(s.p(86.))
            .when(!ready, |b| b.bg(s.hover))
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
                    .reveal_on_tab(&self.protocol.controls_scroll)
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
                .reveal_on_tab(&self.protocol.controls_scroll)
                .justify_start()
                .bg(s.panel)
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
        let available = self.protocol.running.is_none();
        let empty = self.protocol.pdos.is_empty();
        let position = self.value("position", cx).parse::<u8>().ok();
        let mode = self.protocol.mode();
        let table = col().gap(s.p(10.)).flex_none().mt(s.p(6.)).child(
            row()
                .gap(s.p(12.))
                .child(s.heading(self.t("pdoList")))
                .when(!empty && available, |b| {
                    b.child(s.label(self.t("pdoClick")))
                }),
        );
        if empty {
            return table.child(
                col()
                    .justify_center()
                    .items_center()
                    .gap(s.p(10.))
                    .min_h(s.p(148.))
                    .p(s.p(16.))
                    .border_1()
                    .rounded(s.p(9.))
                    .border_color(s.grid)
                    .bg(s.panel)
                    .child(s.icon("list", 27.).text_color(s.faint))
                    .child(s.label(self.t("triggerPdoEmpty")).text_center()),
            );
        }
        let mut rows = s.card().rounded(s.p(8.)).flex_none();
        for (index, pdo) in self.protocol.pdos.iter().enumerate() {
            let selected = pdo.protocol == mode && position == Some(pdo.position);
            let voltage = detection::range(pdo.volt_min_mv, pdo.volt_max_mv);
            let current = pdo
                .cur_ma
                .map(|n| format!("{:.2} A", n as f64 / 1000.))
                .unwrap_or_else(|| "—".into());
            let label = detection::pdo_kind(&pdo.kind)
                .unwrap_or(&pdo.kind)
                .to_owned();
            rows = rows.child(
                row()
                    .id(("pdo", index))
                    .h(s.p(if self.size.height < 720. { 34. } else { 39. }))
                    .flex_none()
                    .gap(s.p(10.))
                    .px(s.p(12.))
                    .when(index > 0, |b| b.border_t_1().border_color(s.grid))
                    .when(selected, |b| b.bg(s.tint).text_color(s.hot))
                    .when(available, |b| {
                        b.focusable()
                            .tab_stop(true)
                            .focus_visible(move |b| b.bg(s.hover))
                            .hover(move |b| b.bg(s.hover))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.fill_pdo(index, cx)))
                    })
                    .child(
                        div()
                            .w(s.p(35.))
                            .font_family(self.mono())
                            .text_color(if selected { s.hot } else { s.muted })
                            .child(format!("#{}", pdo.position)),
                    )
                    .child(
                        row()
                            .w(s.p(90.))
                            .child(s.badge(label, if pdo.programmable { s.hot } else { s.muted })),
                    )
                    .child(
                        div()
                            .font_family(self.mono())
                            .font_weight(FontWeight::MEDIUM)
                            .child(voltage),
                    )
                    .child(spacer())
                    .child(div().font_family(self.mono()).child(current))
                    .child(
                        div()
                            .w(s.p(14.))
                            .text_color(s.hot)
                            .when(selected, |b| b.child("✓")),
                    ),
            );
        }
        table.child(rows)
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
                .reveal_on_tab(&self.protocol.controls_scroll)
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
        let narrow = self.size.width < 800.;
        let gutter = s.p(if self.size.height < 480. { 6. } else { 12. });
        let mut left = s
            .card()
            .id("control-panel")
            .min_w_0()
            .when(!narrow, |b| {
                b.flex_1()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.protocol.controls_scroll)
            })
            .p(s.p(if self.size.width < 970. { 12. } else { 18. }))
            .gap(s.p(16.))
            .child(self.protocol_tabs(cx));
        if let Some(key) = banner {
            left = left.child(
                row()
                    .flex_none()
                    .gap(s.p(8.))
                    .px(s.p(12.))
                    .py(s.p(10.))
                    .bg(s.tint)
                    .rounded(s.p(8.))
                    .child(s.icon("info", 17.).text_color(s.hot))
                    .child(s.label(self.t(key)).text_color(s.hot)),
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
                        .track_scroll(&self.protocol.controls_scroll)
                        .p(gutter)
                        .gap(gutter)
                        .child(left.flex_none())
                        .child(
                            div()
                                .w_full()
                                .flex_none()
                                .h(s.p(390.))
                                .child(self.history_view(cx)),
                        ),
                )
                .child(s.scrollbar(&self.protocol.controls_scroll, cx));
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
                    .p(gutter)
                    .gap(gutter)
                    .child(left)
                    .child(s.scrollbar(&self.protocol.controls_scroll, cx))
                    .child(
                        div()
                            .flex_none()
                            .h_full()
                            .w(relative(0.32))
                            .min_w(s.p(278.))
                            .child(self.history_view(cx)),
                    ),
            )
    }
}
