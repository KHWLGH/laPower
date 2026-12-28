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

fn format_power(volt_max_mv: u32, cur_ma: u32) -> String {
    let watts = f64::from(volt_max_mv) * f64::from(cur_ma) / 1_000_000.;
    if (watts - watts.round()).abs() < 0.05 {
        format!("{:.0} W", watts.round())
    } else {
        format!("{watts:.1} W")
    }
}

impl Desktop {
    pub(super) fn protocol_logical_width(&self) -> f32 {
        self.size.width.max(320.)
    }

    fn protocol_history_width(&self) -> f32 {
        (self.protocol_logical_width() * 0.30).clamp(260., 360.)
    }

    /// Available logical content width inside the left protocol workspace
    /// (`self.size.width` is already divided by `uiScalePercent` in `Desktop::render`).
    pub(super) fn protocol_pane_width(&self) -> f32 {
        let logical = self.protocol_logical_width();
        let pane = if logical < 860. {
            logical
        } else {
            logical - self.protocol_history_width() - 1.
        };
        let pad = if logical < 970. { 24. } else { 32. };
        (pane - pad).max(240.)
    }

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
                "protocol" => 104.,
                "pdType" => 78.,
                "emulation" => 74.,
                "sink" => 76.,
                "triggerHistoryCommandFilter" | "triggerHistoryStatusFilter" => 0.,
                _ => 84.,
            }))
            .when(filter, |b| {
                b.flex_1()
                    .min_w_0()
                    .gap(self.skin.p(4.))
                    .px(self.skin.p(7.))
            })
            .tooltip(shell::tip(if !unlocked {
                self.t("triggerHistoryRunning")
            } else if key == "emulation" {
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
                                if key == "triggerHistoryCommandFilter"
                                    && i == 0
                                    && !this.protocol.command_filter.is_empty()
                                {
                                    this.protocol.command_filter.clear();
                                }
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
        kind: Kind,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let needs_pdm = !matches!(command, Command::PdmOpen { .. } | Command::PdmClose);
        let ready = self.control_ready(needs_pdm);
        let label = if key == "closePdm" { "close" } else { key };
        let hint = if !ready {
            self.control_disabled_reason(needs_pdm).unwrap_or(key)
        } else {
            match key {
                "open" => "openPdm",
                "apply" => "applyPdm",
                _ => key,
            }
        };
        self.skin
            .button(key, "", self.t(label), enabled(ready, kind))
            .when(!ready && kind == Kind::Plain, |b| {
                b.bg(self.skin.bg).border_color(self.skin.grid)
            })
            .tooltip(shell::tip(self.t(hint)))
            .when(ready, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| this.command(command.clone(), cx)))
            })
    }

    /// Top commandbar matching WebView `22dbc30`: PDM controls + live V/I/P telemetry + Cancel.
    /// The `Detection | Trigger` mode switch lives cleanly in `protocol_topbar` inside the workspace.
    fn protocol_toolbar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let config = self.config();
        let busy = self.protocol.running.is_some();
        let pdm = self.protocol.pdm;
        let logical = self.protocol_logical_width();
        let compact = logical < 900.;
        let wrap_bar = logical < 820.;
        let status = if pdm { s.ok } else { s.faint };

        let pdm_status = row()
            .flex_none()
            .h(s.p(28.))
            .px(s.p(6.))
            .gap(s.p(6.))
            .text_size(s.p(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if pdm { s.ink } else { s.muted })
            .whitespace_nowrap()
            .child(s.dot(status))
            .child(self.t(if pdm { "pdmOpen" } else { "pdmClosed" }));

        let mut bar = s
            .toolbar()
            .id("protocol-controls")
            .when(wrap_bar, |b| b.flex_wrap().px(s.p(8.)).gap(s.p(4.)))
            .child(pdm_status)
            .when(!wrap_bar, |b| b.child(s.rule()));

        for key in ["pdType", "emulation", "sink"] {
            bar = bar.child(self.select_protocol_option(key, cx));
        }

        bar = bar
            .when(!wrap_bar, |b| b.child(s.rule()))
            .child(self.command_button(
                "open",
                Command::PdmOpen {
                    config: Some(config.clone()),
                },
                Kind::Plain,
                cx,
            ))
            .child(self.command_button("closePdm", Command::PdmClose, Kind::Plain, cx))
            .child(self.command_button(
                "apply",
                Command::PdmSet {
                    pd_type: config.pd_type,
                    em: config.em,
                    sink: config.sink,
                },
                Kind::Plain,
                cx,
            ));

        let live = self.live.unwrap_or([f64::NAN; 8]);
        let mut telemetry = row()
            .flex_none()
            .h(s.p(28.))
            .px(s.p(4.))
            .gap(s.p(if compact { 7. } else { 11. }));
        for i in 0..3 {
            if i > 0 {
                telemetry = telemetry.child(div().flex_none().w(px(1.)).h(s.p(12.)).bg(s.grid));
            }
            let text = if live[i].is_finite() {
                format!("{:.3}", live[i])
            } else {
                "—".into()
            };
            telemetry = telemetry.child(
                row()
                    .flex_none()
                    .gap(s.p(4.))
                    .child(
                        div()
                            .flex_none()
                            .size(s.p(5.))
                            .rounded_full()
                            .bg(s.colors[i]),
                    )
                    .child(
                        row()
                            .flex_none()
                            .items_baseline()
                            .gap(s.p(2.))
                            .child(
                                self.num(text)
                                    .text_size(s.p(if compact { 11.5 } else { 12.5 }))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(s.ink),
                            )
                            .child(
                                div()
                                    .text_size(s.p(10.5))
                                    .text_color(s.muted)
                                    .child(UNITS[i]),
                            ),
                    ),
            );
        }

        if !wrap_bar {
            bar = bar.child(spacer());
        }
        bar = bar.child(telemetry);
        if busy {
            bar = bar.child(
                s.button("cancel", "dismiss", self.t("cancel"), Kind::Danger)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_command(cx))),
            );
        }
        bar
    }

    /// Workspace topbar matching WebView `.trigger-topbar`:
    /// left `[Detection | Trigger]` segmented switch + right applied-config & firmware status.
    fn protocol_topbar(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut mode_switch = s
            .segments()
            .flex_none()
            .reveal_on_tab(&self.protocol.controls_scroll);
        for (detection, key) in [
            (true, "triggerModeDetection"),
            (false, "triggerModeTrigger"),
        ] {
            mode_switch = mode_switch.child(
                s.seg(key, self.t(key), detection == self.protocol.detection)
                    .min_w(s.p(76.))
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
        let status_color = match key {
            "triggerConfigApplied" => s.ok,
            "triggerConfigPending" => s.warn,
            _ => s.faint,
        };
        row()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap(s.p(8.))
            .pb(s.p(10.))
            .border_b_1()
            .border_color(s.grid)
            .child(mode_switch)
            .child(
                row()
                    .flex_none()
                    .flex_wrap()
                    .gap(s.p(10.))
                    .child(
                        row()
                            .flex_none()
                            .gap(s.p(6.))
                            .child(s.dot(status_color))
                            .child(s.label(self.t(key)).text_size(s.p(11.5))),
                    )
                    .child(
                        row()
                            .flex_none()
                            .gap(s.p(5.))
                            .child(
                                s.label(self.t("triggerFirmware"))
                                    .text_size(s.p(11.5))
                                    .text_color(s.faint),
                            )
                            .child(self.num(firmware).text_size(s.p(11.5)).text_color(s.muted)),
                    ),
            )
    }

    fn value_box(
        &mut self,
        id: &'static str,
        label: &str,
        initial: u32,
        unit: &'static str,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        col()
            .gap(s.p(4.))
            .child(s.label(self.t(label)).text_size(s.p(11.5)))
            .child(
                row()
                    .flex_none()
                    .gap(s.p(5.))
                    .child(self.field(id, initial.to_string(), "", width, cx))
                    .when(!unit.is_empty(), |b| {
                        b.child(
                            div()
                                .flex_none()
                                .font_family(self.mono())
                                .text_size(s.p(11.5))
                                .text_color(s.muted)
                                .child(unit),
                        )
                    }),
            )
    }

    fn fixed_value_box(&self, label: &str, value: u32, unit: &'static str, width: f32) -> Div {
        let s = self.skin;
        col()
            .gap(s.p(4.))
            .child(s.label(self.t(label)).text_size(s.p(11.5)))
            .child(
                row()
                    .flex_none()
                    .gap(s.p(5.))
                    .child(
                        row()
                            .id("fixed-voltage")
                            .flex_none()
                            .w(s.p(width))
                            .h(s.p(28.))
                            .px(s.p(8.))
                            .rounded(s.p(5.))
                            .bg(s.bg)
                            .border_1()
                            .border_color(s.line)
                            .tooltip(shell::tip(self.t("triggerFixedVoltage")))
                            .child(
                                self.num(value.to_string())
                                    .text_size(s.p(12.5))
                                    .text_color(s.muted),
                            ),
                    )
                    .when(!unit.is_empty(), |b| {
                        b.child(
                            div()
                                .flex_none()
                                .font_family(self.mono())
                                .text_size(s.p(11.5))
                                .text_color(s.muted)
                                .child(unit),
                        )
                    }),
            )
    }

    fn target_voltage_mv(&self, fixed: Option<&TriggerPdo>, cx: &App) -> Option<u32> {
        let mode = self.protocol.mode();
        if mode == "pd" {
            if let Some(pdo) = fixed {
                return Some(pdo.volt_max_mv);
            }
        }
        if matches!(mode, "qc" | "fcp" | "afc" | "sfcp") {
            return match voltages(mode).get(self.protocol.fixed).copied() {
                Some("5V") => Some(5000),
                Some("9V") => Some(9000),
                Some("12V") => Some(12000),
                Some("20V") => Some(20000),
                _ => None,
            };
        }
        if matches!(mode, "pd" | "ufcs" | "qc3" | "scp" | "vfcp") {
            return if self.fields.contains_key("voltage") {
                self.value("voltage", cx).parse::<u32>().ok()
            } else {
                Some(self.protocol.voltage)
            };
        }
        None
    }

    fn trigger_form(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mode = self.protocol.mode();
        let ready = self.control_ready(true);
        let disabled_hint = self.control_disabled_reason(true);
        let compact_fields = self.protocol_pane_width() < 640.;
        let field_w = if compact_fields { 78. } else { 96. };
        let pos_w = if compact_fields { 52. } else { 60. };

        let position = if self.fields.contains_key("position") {
            self.value("position", cx).parse::<u8>().ok()
        } else {
            Some(self.protocol.position)
        };
        let fixed = position.and_then(|p| self.protocol.fixed_pdo(p).cloned());
        let target_mv = self.target_voltage_mv(fixed.as_ref(), cx);
        let hv_epr = target_mv.filter(|&mv| mv > 20_000);

        let mut form = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_end()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .gap(s.p(if compact_fields { 8. } else { 12. }))
            .flex_wrap()
            .child(
                col()
                    .gap(s.p(4.))
                    .child(s.label(self.t("protocol")).text_size(s.p(11.5)))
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
                pos_w,
                cx,
            ));
        }
        if matches!(mode, "qc" | "fcp" | "afc" | "sfcp") {
            form = form.child(
                col()
                    .gap(s.p(4.))
                    .child(s.label(self.t("voltage")).text_size(s.p(11.5)))
                    .child(self.select_protocol_option("voltage", cx)),
            );
        } else if let Some(pdo) = fixed.as_ref().filter(|_| mode == "pd") {
            form = form.child(self.fixed_value_box("voltage", pdo.volt_max_mv, "mV", field_w));
        } else if matches!(mode, "pd" | "ufcs" | "qc3" | "scp" | "vfcp") {
            form = form.child(self.value_box(
                "voltage",
                "voltage",
                self.protocol.voltage,
                "mV",
                field_w,
                cx,
            ));
        }
        if matches!(mode, "pd" | "ufcs" | "scp" | "vfcp") {
            form = form.child(self.value_box(
                "current",
                "current",
                self.protocol.current,
                "mA",
                field_w,
                cx,
            ));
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
                    .when(!ready, |b| {
                        b.bg(s.bg)
                            .border_color(s.grid)
                            .when_some(disabled_hint, |b, key| b.tooltip(shell::tip(self.t(key))))
                    })
                    .when(ready, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.command(Command::Qc3Adjust { steps }, cx)
                        }))
                    }),
                );
            }
        }
        if let Some(mv) = hv_epr {
            let extreme = mv > 28_000;
            let hv_color = if extreme { s.danger } else { s.warn };
            let tag = format!(
                "{} {:.1}V",
                if extreme { "HV" } else { "EPR" },
                f64::from(mv) / 1000.
            );
            form = form.child(
                row()
                    .flex_none()
                    .h(s.p(28.))
                    .px(s.p(4.))
                    .gap(s.p(5.))
                    .child(s.dot(hv_color))
                    .child(
                        self.num(tag)
                            .text_size(s.p(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hv_color),
                    ),
            );
        }
        let trigger_kind = if hv_epr.is_some_and(|mv| mv > 28_000) {
            Kind::Danger
        } else {
            Kind::Primary
        };
        form = form.child(
            s.button(
                "trigger",
                "flash",
                self.t("trigger"),
                enabled(ready, trigger_kind),
            )
            .min_w(s.p(86.))
            .when(!ready, |b| {
                b.bg(s.bg)
                    .border_color(s.grid)
                    .when_some(disabled_hint, |b, key| b.tooltip(shell::tip(self.t(key))))
            })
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
            .w_full()
            .min_w_0()
            .gap(s.p(16.))
            .flex_none()
            .child(
                col()
                    .w_full()
                    .min_w_0()
                    .gap(s.p(10.))
                    .flex_none()
                    .child(
                        row()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .justify_between()
                            .reveal_on_tab(&self.protocol.controls_scroll)
                            .gap(s.p(6.))
                            .child(s.heading(self.t("voltageTrigger")))
                            .child(
                                row()
                                    .flex_none()
                                    .gap(s.p(6.))
                                    .child(self.command_button(
                                        "readPdo",
                                        Command::PdPdo,
                                        Kind::Plain,
                                        cx,
                                    ))
                                    .child(self.command_button(
                                        "protocolReset",
                                        Command::Reset,
                                        Kind::Plain,
                                        cx,
                                    )),
                            ),
                    )
                    .child(form),
            )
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
                .text_color(s.muted)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.protocol.advanced = !this.protocol.advanced;
                    cx.notify();
                })),
            )
            .when(self.protocol.advanced, |page| {
                page.child(self.advanced_commands(cx))
            })
    }

    fn pdo_cell(
        &self,
        index: usize,
        pdo: &TriggerPdo,
        selected: bool,
        available: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let s = self.skin;
        let voltage = detection::range(pdo.volt_min_mv, pdo.volt_max_mv);
        let current = pdo
            .cur_ma
            .map(|n| format!("{:.2} A", f64::from(n) / 1000.))
            .unwrap_or_else(|| "—".into());
        let power = pdo.cur_ma.map(|ma| format_power(pdo.volt_max_mv, ma));
        let label = detection::pdo_kind(&pdo.kind)
            .unwrap_or(&pdo.kind)
            .to_owned();
        let high_v = pdo.volt_max_mv > 20_000;
        let extreme_v = pdo.volt_max_mv > 28_000;
        let kind_color = if extreme_v {
            s.danger
        } else if high_v {
            s.warn
        } else if pdo.programmable {
            s.hot
        } else {
            s.muted
        };
        row()
            .id(("pdo", index))
            .flex_1()
            .min_w_0()
            .h(s.p(38.))
            .px(s.p(12.))
            .gap(s.p(8.))
            .when(selected, |b| b.bg(s.tint))
            .when(available, |b| {
                b.focusable()
                    .tab_stop(true)
                    .focus_visible(move |b| b.bg(s.hover))
                    .hover(move |b| b.bg(s.hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.fill_pdo(index, cx)))
            })
            .child(
                self.num(format!("#{}", pdo.position))
                    .flex_none()
                    .w(s.p(24.))
                    .text_size(s.p(11.5))
                    .text_color(if selected { s.hot } else { s.faint }),
            )
            .child(
                div()
                    .flex_none()
                    .w(s.p(58.))
                    .truncate()
                    .text_size(s.p(11.5))
                    .font_weight(if pdo.programmable || high_v {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(kind_color)
                    .child(label),
            )
            .when(high_v, |b| {
                b.child(s.dot(if extreme_v { s.danger } else { s.warn }))
            })
            .child(
                self.num(voltage)
                    .flex_none()
                    .text_size(s.p(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if extreme_v {
                        s.danger
                    } else if high_v {
                        s.warn
                    } else {
                        s.ink
                    }),
            )
            .child(spacer())
            .child(
                self.num(current)
                    .flex_none()
                    .text_size(s.p(12.))
                    .text_color(s.muted),
            )
            .when_some(power, |b, watts| {
                b.child(
                    self.num(watts)
                        .flex_none()
                        .w(s.p(42.))
                        .text_right()
                        .text_size(s.p(11.))
                        .text_color(s.faint),
                )
            })
            .child(
                div()
                    .flex_none()
                    .w(s.p(14.))
                    .text_right()
                    .text_size(s.p(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(s.hot)
                    .when(selected, |b| b.child("✓")),
            )
    }

    fn pdo_table(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let available = self.protocol.running.is_none();
        let empty = self.protocol.pdos.is_empty();
        let position = self.value("position", cx).parse::<u8>().ok();
        let mode = self.protocol.mode();
        let header = row()
            .w_full()
            .min_w_0()
            .gap(s.p(8.))
            .child(s.section_label(self.t("pdoList")).text_color(s.ink))
            .when(!empty, |b| {
                b.child(
                    self.num(self.protocol.pdos.len().to_string())
                        .text_size(s.p(11.))
                        .text_color(s.faint),
                )
            })
            .when(!empty && available, |b| {
                b.child(
                    s.label(self.t("pdoClick"))
                        .text_size(s.p(11.5))
                        .text_color(s.faint),
                )
            });
        if empty {
            return col()
                .w_full()
                .min_w_0()
                .gap(s.p(8.))
                .flex_none()
                .child(header)
                .child(
                    col()
                        .w_full()
                        .min_w_0()
                        .justify_center()
                        .items_center()
                        .min_h(s.p(88.))
                        .px(s.p(16.))
                        .py(s.p(20.))
                        .border_t_1()
                        .border_color(s.grid)
                        .child(
                            div()
                                .text_size(s.p(12.))
                                .text_color(s.faint)
                                .text_center()
                                .child(self.t("triggerPdoEmpty")),
                        ),
                );
        }
        let cols = if self.protocol_pane_width() >= 560. {
            2
        } else {
            1
        };
        let mut group = s.card().w_full().min_w_0().flex_none();
        let items: Vec<(usize, &TriggerPdo)> = self.protocol.pdos.iter().enumerate().collect();
        for (row_idx, chunk) in items.chunks(cols).enumerate() {
            if row_idx > 0 {
                group = group.child(s.inset_divider());
            }
            let mut line = row().w_full().min_w_0().flex_none();
            for (col_idx, &(index, pdo)) in chunk.iter().enumerate() {
                if col_idx > 0 {
                    line = line.child(div().flex_none().w(px(1.)).h(s.p(22.)).bg(s.grid));
                }
                let selected = pdo.protocol == mode && position == Some(pdo.position);
                line = line.child(self.pdo_cell(index, pdo, selected, available, cx));
            }
            for _ in chunk.len()..cols {
                line = line
                    .child(div().flex_none().w(px(1.)).h(s.p(22.)).bg(s.grid))
                    .child(div().flex_1().min_w_0());
            }
            group = group.child(line);
        }
        col()
            .w_full()
            .min_w_0()
            .gap(s.p(8.))
            .flex_none()
            .child(header)
            .child(group)
    }

    fn advanced_commands(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut page = col()
            .w_full()
            .min_w_0()
            .gap(s.p(8.))
            .pl(s.p(10.))
            .border_l_1()
            .border_color(s.grid)
            .flex_none();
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
            let needs_pdm = id != "command";
            let ready = self.control_ready(needs_pdm);
            let disabled_hint = self.control_disabled_reason(needs_pdm);
            let mut line = row()
                .w_full()
                .min_w_0()
                .reveal_on_tab(&self.protocol.controls_scroll)
                .gap(s.p(6.))
                .flex_wrap()
                .child(self.field(
                    id,
                    initial,
                    placeholder,
                    if initial.is_empty() { 240. } else { 110. },
                    cx,
                ))
                .child(
                    s.button(key, "", self.t(key), enabled(ready, Kind::Plain))
                        .when(!ready, |b| {
                            b.bg(s.bg)
                                .border_color(s.grid)
                                .when_some(disabled_hint, |b, reason| {
                                    b.tooltip(shell::tip(self.t(reason)))
                                })
                        })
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
                    Kind::Plain,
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
                    Kind::Plain,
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
        let logical = self.protocol_logical_width();
        let narrow = logical < 860.;
        let pad_x = if logical < 970. { 12. } else { 16. };
        let mut content = col()
            .flex_none()
            .w_full()
            .min_w_0()
            .px(s.p(pad_x))
            .py(s.p(12.))
            .gap(s.p(12.))
            .child(self.protocol_topbar(cx));
        if let Some(key) = banner {
            content = content.child(
                row()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .gap(s.p(8.))
                    .px(s.p(10.))
                    .py(s.p(7.))
                    .bg(s.tint)
                    .rounded(s.p(6.))
                    .child(s.icon("info", 14.).text_color(s.hot))
                    .child(s.label(self.t(key)).flex_1().min_w_0().text_color(s.ink)),
            );
        }
        content = content.child(if self.protocol.detection {
            self.detection_view(cx)
        } else {
            self.trigger_form(cx)
        });

        if narrow {
            return col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .bg(s.panel)
                .child(self.protocol_toolbar(cx))
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .child(
                            col()
                                .id("protocol-stack")
                                .w_full()
                                .min_h_0()
                                .min_w_0()
                                .flex_1()
                                .overflow_y_scroll()
                                .track_scroll(&self.protocol.controls_scroll)
                                .child(content)
                                .child(s.hairline_h())
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex_none()
                                        .h(s.p(380.))
                                        .child(self.history_view(cx)),
                                ),
                        )
                        .child(s.scrollbar(&self.protocol.controls_scroll, cx)),
                );
        }

        let hist_w = self.protocol_history_width();
        let left = s.dock_panel().flex_1().h_full().min_w_0().child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
                    col()
                        .id("control-panel")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.protocol.controls_scroll)
                        .child(content),
                )
                .child(s.scrollbar(&self.protocol.controls_scroll, cx)),
        );

        col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(s.panel)
            .child(self.protocol_toolbar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(left)
                    .child(s.hairline_v())
                    .child(
                        div()
                            .flex_none()
                            .h_full()
                            .w(s.p(hist_w))
                            .min_w_0()
                            .child(self.history_view(cx)),
                    ),
            )
    }
}
