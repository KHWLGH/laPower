// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use std::io::Write;

impl Desktop {
    fn history_text(&self) -> String {
        let mut text = String::new();
        for entry in &self.protocol.history {
            text.push_str(&format!(
                "[{}]  {}   {} ms\n{}\n{}\n{}\n",
                entry.time,
                self.t(entry.status),
                entry.elapsed,
                entry.title,
                entry.progress,
                entry.reply
            ));
            if entry.truncated {
                text.push_str(&self.t("triggerHistoryTruncated"));
            }
            text.push('\n');
        }
        text
    }

    fn export_history(&mut self, cx: &mut Context<Self>) {
        if self.files.busy || self.protocol.history.is_empty() {
            return;
        }
        let text = self.history_text();
        self.files.busy = true;
        cx.notify();
        let picker = rfd::AsyncFileDialog::new()
            .set_file_name(files::filename("txt"))
            .add_filter(self.t("textFile"), &["txt"]);
        cx.spawn(async move |this, cx| {
            let selected = picker.save_file().await;
            let _ = this.update(cx, |this, cx| {
                let Some(file) = selected else {
                    this.files.busy = false;
                    this.run_pending(cx);
                    cx.notify();
                    return;
                };
                let path = file.path().to_owned();
                this.work(
                    cx,
                    move || {
                        let temp = files::stage(&path, |out| out.write_all(text.as_bytes()))?;
                        temp.persist(&path).map_err(|e| e.error)
                    },
                    |this, result, cx| {
                        this.files.busy = false;
                        match result {
                            Ok(_) => this.alert(this.t("triggerHistoryExported"), cx),
                            Err(e) => this.alert(
                                this.t("triggerHistoryExportFailed")
                                    .replace("{detail}", &e.to_string()),
                                cx,
                            ),
                        }
                        this.run_pending(cx);
                    },
                );
            });
        })
        .detach();
    }

    fn fill_history(&mut self, cmd: Command, cx: &mut Context<Self>) {
        self.protocol.detection = false;
        self.protocol.controls_scroll.set_offset(Point::default());
        match cmd {
            Command::PdReq {
                position,
                volt_mv,
                cur_ma,
            } => {
                let voltage = volt_mv
                    .or_else(|| self.protocol.fixed_pdo(position).map(|pdo| pdo.volt_max_mv))
                    .unwrap_or(5000);
                self.populate("pd", position, voltage, cur_ma.unwrap_or(3000));
            }
            Command::Ufcs {
                req,
                volt_mv,
                cur_ma,
            } => self.populate("ufcs", req, volt_mv.unwrap_or(5000), cur_ma.unwrap_or(3000)),
            Command::Qc3 { volt_mv } => self.populate("qc3", 1, volt_mv, 3000),
            Command::Scp { volt_mv, cur_ma } => self.populate("scp", 1, volt_mv, cur_ma),
            Command::Vfcp { volt_mv, cur_ma } => self.populate("vfcp", 1, volt_mv, cur_ma),
            Command::Entry { protocol } => self.protocol.id_for(&protocol),
            Command::PdmSet { pd_type, em, sink }
            | Command::PdmOpen {
                config: Some(PdmConfig { pd_type, em, sink }),
            } => {
                self.set(
                    "km003cPdm",
                    json!({"pdType":pd_type,"em":em,"sink":sink}),
                    cx,
                );
            }
            Command::Qc { ref voltage }
            | Command::Fcp { ref voltage }
            | Command::Afc { ref voltage }
            | Command::Sfcp { ref voltage } => {
                let value = serde_json::to_value(&cmd).unwrap();
                self.protocol.id_for(value["type"].as_str().unwrap());
                self.protocol.fixed = ["5V", "9V", "12V", "20V"]
                    .iter()
                    .position(|v| *v == voltage)
                    .unwrap_or(0);
            }
            other => {
                let (key, value) = match other {
                    Command::Raw { command } => ("command", command),
                    Command::PdData { hex } => ("payload", hex),
                    Command::PdCmd { cmd } => ("pdCmd", cmd.to_string()),
                    Command::UfcsCmd { cmd } => ("ufcsCmd", cmd.to_string()),
                    _ => return,
                };
                self.protocol.advanced = true;
                self.fill_field(key, value, cx);
            }
        }
        cx.notify();
    }

    fn history_entry(&self, index: usize, entry: &Entry, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let running = entry.status == "triggerHistoryRunning";
        let status = match entry.status {
            "triggerHistorySuccess" => s.ok,
            "triggerHistoryFailure" => s.danger,
            "triggerHistoryPartial" => s.warn,
            "triggerHistoryCancelled" => s.muted,
            _ => s.hot,
        };
        let text = entry.title.clone();
        let command = entry.command.clone();
        let fill = !matches!(
            command,
            Command::PdPdo
                | Command::Reset
                | Command::List { .. }
                | Command::PdmClose
                | Command::Qc3Adjust { .. }
        ) && self.protocol.running.is_none();
        let mut card = col()
            .w_full()
            .min_w_0()
            .flex_none()
            .gap(s.p(4.))
            .py(s.p(10.))
            .px(s.p(12.))
            .child(
                row()
                    .w_full()
                    .min_w_0()
                    .gap(s.p(8.))
                    .child(
                        self.num(entry.time.clone())
                            .flex_none()
                            .text_size(s.p(11.))
                            .text_color(s.faint),
                    )
                    .child(spacer())
                    .when(!running, |b| {
                        b.child(
                            self.num(format!("{} ms", entry.elapsed))
                                .flex_none()
                                .text_size(s.p(11.))
                                .text_color(s.faint),
                        )
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_size(s.p(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(status)
                            .child(self.t(entry.status)),
                    ),
            )
            .child(
                self.num(text.clone())
                    .w_full()
                    .min_w_0()
                    .text_size(s.p(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(s.ink),
            );
        if entry.truncated {
            card = card.child(
                s.label(self.t("triggerHistoryTruncated"))
                    .w_full()
                    .min_w_0()
                    .text_size(s.p(11.))
                    .text_color(s.warn),
            );
        }
        let show_label = !entry.progress.is_empty() && !entry.reply.is_empty();
        for (part, (label, body)) in [
            ("triggerHistoryProgress", &entry.progress),
            ("triggerHistoryReply", &entry.reply),
        ]
        .into_iter()
        .enumerate()
        {
            if !body.is_empty() {
                let body_text = body.trim_end().to_owned();
                let tall = body_text.lines().count() > 6 || body_text.len() > 360;
                card = card.child(
                    col()
                        .w_full()
                        .min_w_0()
                        .gap(s.p(2.))
                        .ml(s.p(2.))
                        .pl(s.p(9.))
                        .py(s.p(2.))
                        .border_l_1()
                        .border_color(s.line)
                        .when(show_label, |b| {
                            b.child(s.section_label(self.t(label)).text_color(s.faint))
                        })
                        .child(
                            div()
                                .id(("history-body", index * 2 + part))
                                .w_full()
                                .min_w_0()
                                .when(tall, |b| b.max_h(s.p(148.)).overflow_y_scroll())
                                .child(
                                    self.num(body_text)
                                        .w_full()
                                        .min_w_0()
                                        .text_size(s.p(11.5))
                                        .text_color(s.muted),
                                ),
                        ),
                );
            }
        }
        card.child(
            row()
                .w_full()
                .min_w_0()
                .reveal_on_tab(&self.protocol.history_scroll)
                .gap(s.p(6.))
                .pt(s.p(2.))
                .flex_wrap()
                .child(
                    s.button(
                        ("copy-cmd", index),
                        "",
                        self.t("triggerHistoryCopyCommand"),
                        Kind::Flat,
                    )
                    .px(s.p(4.))
                    .h(s.p(21.))
                    .text_size(s.p(11.))
                    .text_color(s.faint)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_text(text.clone(), cx))),
                )
                .when(fill, |b| {
                    b.child(
                        s.button(
                            ("fill-form", index),
                            "",
                            self.t("triggerHistoryFillForm"),
                            Kind::Flat,
                        )
                        .px(s.p(4.))
                        .h(s.p(21.))
                        .text_size(s.p(11.))
                        .text_color(s.hot)
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.fill_history(command.clone(), cx)
                            }),
                        ),
                    )
                }),
        )
    }

    pub(super) fn history_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let count = self.protocol.history.len();
        let query = self.value("historySearch", cx).to_lowercase();
        let filter_key = (
            self.protocol.command_filter.clone(),
            self.protocol.status,
            query.clone(),
        );
        if self.protocol.last_history_filter != filter_key {
            self.protocol.last_history_filter = filter_key;
            self.protocol.history_scroll.set_offset(Point::default());
        }
        let can_export = !self.files.busy && count > 0;
        let can_clear = self.protocol.running.is_none() && count > 0;
        let filter = self
            .field(
                "historySearch",
                "",
                self.t("triggerHistorySearch"),
                200.,
                cx,
            )
            .w_full()
            .min_w_0();
        let mut list = col()
            .id("history-entries")
            .w_full()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.protocol.history_scroll)
            .min_h_0()
            .flex_1();
        let mut shown = 0usize;
        for (index, entry) in self.protocol.history.iter().enumerate() {
            if !self.protocol.command_filter.is_empty()
                && self.protocol.command_filter != entry.kind
            {
                continue;
            }
            if self.protocol.status > 0 && STATUSES[self.protocol.status] != entry.status {
                continue;
            }
            if !query.is_empty()
                && ![&entry.title, &entry.progress, &entry.reply]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&query))
            {
                continue;
            }
            if shown > 0 {
                list = list.child(s.inset_divider());
            }
            shown += 1;
            list = list.child(self.history_entry(index, entry, cx));
        }
        if shown == 0 {
            list = list.child(
                col()
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .px(s.p(16.))
                    .child(
                        div()
                            .text_size(s.p(12.))
                            .text_color(s.faint)
                            .text_center()
                            .child(self.t(if count == 0 {
                                "triggerHistoryEmpty"
                            } else {
                                "triggerHistoryNoMatch"
                            })),
                    ),
            );
        }
        let count_label = self
            .t("triggerHistoryCount")
            .replace("{count}", &count.to_string());
        let header = row()
            .w_full()
            .min_w_0()
            .gap(s.p(2.))
            .child(
                s.heading(self.t("triggerHistoryTitle"))
                    .text_size(s.p(if self.size.width < 1050. { 12.5 } else { 13. }))
                    .whitespace_nowrap(),
            )
            .child(
                self.num(count.to_string())
                    .id("command-count")
                    .ml(s.p(6.))
                    .text_size(s.p(11.5))
                    .text_color(s.faint)
                    .tooltip(shell::tip(count_label)),
            )
            .child(spacer())
            .child(
                s.button(
                    "copy-log",
                    "square-multiple",
                    "",
                    enabled(count > 0, Kind::Flat),
                )
                .h(s.p(24.))
                .px(s.p(5.))
                .tooltip(shell::tip(self.t("triggerHistoryCopyAll")))
                .when(count > 0, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(this.history_text()));
                        this.notify_for(this.t("triggerCopied"), Duration::from_secs(2), cx);
                    }))
                }),
            )
            .child(
                s.button(
                    "export-log",
                    "arrow-export",
                    "",
                    enabled(can_export, Kind::Flat),
                )
                .h(s.p(24.))
                .px(s.p(5.))
                .tooltip(shell::tip(self.t("triggerHistoryExport")))
                .when(can_export, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.export_history(cx)))
                }),
            )
            .child(
                s.button("clear-log", "delete", "", enabled(can_clear, Kind::Flat))
                    .h(s.p(24.))
                    .px(s.p(5.))
                    .tooltip(shell::tip(self.t("clear")))
                    .when(can_clear, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| {
                            this.protocol.history.clear();
                            this.protocol.command_filter.clear();
                            this.protocol.status = 0;
                            this.protocol.history_scroll.set_offset(Point::default());
                            this.fill_field("historySearch", String::new(), cx);
                            cx.notify();
                        }))
                    }),
            );
        s.dock_panel()
            .size_full()
            .min_w_0()
            .child(
                col()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px(s.p(12.))
                    .py(s.p(10.))
                    .gap(s.p(7.))
                    .bg(s.panel)
                    .border_b_1()
                    .border_color(s.grid)
                    .child(header)
                    .child(
                        row()
                            .w_full()
                            .min_w_0()
                            .gap(s.p(6.))
                            .child(self.select_protocol_option("triggerHistoryCommandFilter", cx))
                            .child(self.select_protocol_option("triggerHistoryStatusFilter", cx)),
                    )
                    .child(filter),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(list)
                    .child(s.scrollbar(&self.protocol.history_scroll, cx)),
            )
    }
}
