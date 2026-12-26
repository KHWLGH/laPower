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
        let picker = rfd::AsyncFileDialog::new()
            .set_file_name(files::filename("txt"))
            .add_filter(self.t("textFile"), &["txt"]);
        cx.spawn(async move |this, cx| {
            let selected = picker.save_file().await;
            let _ = this.update(cx, |this, cx| {
                let Some(file) = selected else {
                    this.files.busy = false;
                    this.run_pending(cx);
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
        let status = match entry.status {
            "triggerHistorySuccess" => s.good,
            "triggerHistoryFailure" => s.danger,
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
            .flex_none()
            .gap(s.p(7.))
            .py(s.p(13.))
            .px(s.p(14.))
            .border_b_1()
            .border_color(s.line)
            .child(
                row()
                    .gap(s.p(9.))
                    .child(s.label(entry.time.clone()).font_family(self.mono()))
                    .child(spacer())
                    .child(s.label(format!("{} ms", entry.elapsed)))
                    .child(div().text_color(status).child(self.t(entry.status))),
            )
            .child(
                div()
                    .font_family(self.mono())
                    .font_weight(FontWeight::MEDIUM)
                    .child(text.clone()),
            )
            .child(
                row()
                    .gap(s.p(4.))
                    .flex_wrap()
                    .child(
                        s.button(
                            ("copy-cmd", index),
                            "",
                            self.t("triggerHistoryCopyCommand"),
                            Kind::Flat,
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                        })),
                    )
                    .child(
                        s.button(
                            ("fill-form", index),
                            "",
                            self.t("triggerHistoryFillForm"),
                            enabled(fill, Kind::Flat),
                        )
                        .when(fill, |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                this.fill_history(command.clone(), cx)
                            }))
                        }),
                    ),
            );
        if entry.truncated {
            card = card.child(s.label(self.t("triggerHistoryTruncated")));
        }
        for (label, body) in [
            ("triggerHistoryProgress", &entry.progress),
            ("triggerHistoryReply", &entry.reply),
        ] {
            if !body.is_empty() {
                card = card.child(s.label(self.t(label))).child(
                    div()
                        .font_family(self.mono())
                        .child(body.trim_end().to_owned()),
                );
            }
        }
        card
    }

    pub(super) fn history_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let count = self.protocol.history.len();
        let query = self.value("historySearch", cx).to_lowercase();
        let panel = if self.size.width < 735. {
            self.size.width
        } else {
            (self.size.width * 0.32).max(256.)
        };
        let filter = self.field(
            "historySearch",
            "",
            self.t("triggerHistorySearch"),
            panel - 30.,
            cx,
        );
        let mut list = col()
            .id("history-entries")
            .overflow_y_scroll()
            .min_h_0()
            .flex_1();
        let mut any = false;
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
            any = true;
            list = list.child(self.history_entry(index, entry, cx));
        }
        if !any {
            list = list.child(
                s.label(self.t(if count == 0 {
                    "triggerHistoryEmpty"
                } else {
                    "triggerHistoryNoMatch"
                }))
                .p(s.p(14.)),
            );
        }
        col()
            .size_full()
            .bg(s.panel)
            .child(
                col()
                    .flex_none()
                    .p(s.p(12.))
                    .gap(s.p(9.))
                    .border_b_1()
                    .border_color(s.line)
                    .child(
                        row()
                            .justify_between()
                            .child(s.heading(self.t("triggerHistoryTitle")))
                            .child(
                                s.label(
                                    self.t("triggerHistoryCount")
                                        .replace("{count}", &count.to_string()),
                                ),
                            ),
                    )
                    .child(
                        row()
                            .gap(s.p(4.))
                            .flex_wrap()
                            .child(
                                s.button(
                                    "copy-log",
                                    "",
                                    self.t("triggerHistoryCopyAll"),
                                    Kind::Flat,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            this.history_text(),
                                        ));
                                        this.alert(this.t("triggerCopied"), cx);
                                    },
                                )),
                            )
                            .child(
                                s.button(
                                    "export-log",
                                    "",
                                    self.t("triggerHistoryExport"),
                                    Kind::Flat,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.export_history(cx))),
                            )
                            .child(
                                s.button(
                                    "clear-log",
                                    "",
                                    self.t("clear"),
                                    enabled(self.protocol.running.is_none(), Kind::Flat),
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if this.protocol.running.is_none() {
                                            this.protocol.history.clear();
                                            this.protocol.command_filter.clear();
                                            this.protocol.status = 0;
                                            cx.notify();
                                        }
                                    },
                                )),
                            ),
                    )
                    .child(
                        row()
                            .gap(s.p(5.))
                            .flex_wrap()
                            .child(self.select_protocol_option("triggerHistoryCommandFilter", cx))
                            .child(self.select_protocol_option("triggerHistoryStatusFilter", cx)),
                    )
                    .child(filter),
            )
            .child(list)
    }
}
