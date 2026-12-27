// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use shell::tip;

pub(super) fn leaf(value: &Value) -> String {
    match value {
        Value::String(v) => v.clone(),
        Value::Null => "—".into(),
        _ => value.to_string(),
    }
}

fn bus(event: &PdEvent) -> String {
    let v = event
        .vbus
        .filter(|v| v.is_finite())
        .map(|v| format!("{v:.3}V"));
    let i = event
        .ibus
        .filter(|v| v.is_finite())
        .map(|i| format!("{i:.3}A"));
    [v, i].into_iter().flatten().collect::<Vec<_>>().join("/")
}

fn bits(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    if text.len() <= 64 && text.bytes().all(|b| b == b'0' || b == b'1') {
        if let Ok(value) = u64::from_str_radix(text, 2) {
            return format!("0x{value:0width$X}", width = text.len().div_ceil(4));
        }
    }
    text.into()
}

fn bit_range(node: &Value) -> String {
    node["bit_loc"]
        .as_array()
        .filter(|v| v.len() == 2)
        .map(|v| {
            if v[0] == v[1] {
                format!("[{}]", v[0])
            } else {
                format!("[{}:{}]", v[0], v[1])
            }
        })
        .unwrap_or_default()
}

fn wire_bytes(report: &[u8]) -> &[u8] {
    if let [0xfe, count, _, payload @ ..] = report {
        return &payload[..usize::from(count.saturating_sub(1)).min(payload.len())];
    }
    report
}

fn direction_color(direction: &str, s: Skin) -> Hsla {
    if direction.contains("Plug") || direction == "CBL" {
        s.warn
    } else if direction.contains('←') || direction == "SNK" {
        s.colors[1]
    } else if direction.contains('→') || direction == "SRC" {
        s.hot
    } else {
        s.muted
    }
}

fn msg_style(kind: &str, s: Skin) -> (Hsla, bool) {
    match kind {
        "Reject" | "Wait" | "Soft Reset" | "Hard Reset" => (s.danger, true),
        "Request" | "EPR Request" | "PR Swap" | "DR Swap" | "VCONN Swap" => (s.hot, true),
        "Accept" | "PS RDY" => (s.ok, false),
        "Source Cap" | "EPR Src Cap" | "Src Cap Ext" => (s.colors[0], false),
        "GoodCRC" => (s.faint, false),
        _ => (s.ink, false),
    }
}

fn leaf_row(
    id: (&'static str, usize),
    entry: &Value,
    s: Skin,
    mono: &SharedString,
    value: String,
    compact_grid: bool,
) -> Stateful<Div> {
    let heading = entry["field"].as_str().unwrap_or_default().to_owned();
    let raw = bits(
        entry["raw"]
            .as_str()
            .filter(|v| v.len() <= 64)
            .unwrap_or(""),
    );
    let loc = bit_range(entry);
    let show_raw = !raw.is_empty() && raw != value && raw.len() <= 18;
    let tip_text = match (loc.is_empty(), raw.is_empty()) {
        (false, false) => format!("{heading}  {loc}  {raw}"),
        (false, true) => format!("{heading}  {loc}"),
        (true, false) => format!("{heading}  {raw}"),
        (true, true) => format!("{heading}: {value}"),
    };
    row()
        .id(id)
        .flex_none()
        .min_w_0()
        .h(s.p(23.))
        .px(s.p(4.))
        .gap(s.p(8.))
        .border_b_1()
        .border_color(s.grid)
        .when(compact_grid, |b| b.flex_1())
        .tooltip(tip(tip_text))
        .when(!loc.is_empty(), |b| {
            b.child(
                div()
                    .flex_none()
                    .w(s.p(46.))
                    .font_family(mono.clone())
                    .font_features(tabular_features())
                    .text_size(s.p(10.5))
                    .text_color(s.faint)
                    .child(loc),
            )
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(s.p(11.5))
                .text_color(s.muted)
                .child(heading),
        )
        .child(
            div()
                .flex_none()
                .max_w(s.p(240.))
                .truncate()
                .font_family(mono.clone())
                .font_features(tabular_features())
                .text_size(s.p(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(s.ink)
                .child(value),
        )
        .when(show_raw, |b| {
            b.child(
                div()
                    .flex_none()
                    .font_family(mono.clone())
                    .font_features(tabular_features())
                    .text_size(s.p(10.5))
                    .text_color(s.faint)
                    .child(raw),
            )
        })
}

/// Calm hierarchical tree / key-value inspector (Blender / macOS Inspector style).
fn inspector(
    node: &Value,
    s: Skin,
    depth: usize,
    mono: &SharedString,
    two_col: bool,
    seed: usize,
) -> Div {
    let mut group = col().flex_none().w_full();
    let name = node["field"].as_str().unwrap_or("");
    let quick = node["quick_pdo"]
        .as_str()
        .or_else(|| node["quick_rdo"].as_str())
        .unwrap_or("");
    let raw = bits(node["raw"].as_str().filter(|v| v.len() <= 64).unwrap_or(""));
    let loc = bit_range(node);
    if depth > 0 {
        group = group.child(
            row()
                .flex_none()
                .h(s.p(if depth == 1 { 26. } else { 24. }))
                .px(s.p(4.))
                .gap(s.p(8.))
                .when(depth == 1, |b| {
                    b.mt(s.p(8.)).pt(s.p(4.)).border_t_1().border_color(s.grid)
                })
                .when(depth > 1, |b| b.mt(s.p(4.)))
                .child(
                    div()
                        .text_size(s.p(if depth == 1 { 11. } else { 11.5 }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if depth == 1 { s.muted } else { s.ink })
                        .child(name.to_owned()),
                )
                .when(!quick.is_empty(), |b| {
                    b.child(
                        div()
                            .font_family(mono.clone())
                            .font_features(tabular_features())
                            .text_size(s.p(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(s.ok)
                            .child(quick.to_owned()),
                    )
                })
                .child(spacer())
                .when(!loc.is_empty(), |b| {
                    b.child(
                        div()
                            .flex_none()
                            .font_family(mono.clone())
                            .font_features(tabular_features())
                            .text_size(s.p(10.5))
                            .text_color(s.faint)
                            .child(loc),
                    )
                })
                .when(!raw.is_empty(), |b| {
                    b.child(
                        div()
                            .flex_none()
                            .font_family(mono.clone())
                            .font_features(tabular_features())
                            .text_size(s.p(10.5))
                            .text_color(s.muted)
                            .child(raw),
                    )
                }),
        );
    }
    let Some(children) = node["value"].as_array() else {
        return group.child(
            div()
                .px(s.p(8.))
                .py(s.p(4.))
                .font_family(mono.clone())
                .font_features(tabular_features())
                .text_size(s.p(11.5))
                .text_color(s.ink)
                .child(leaf(&node["value"])),
        );
    };
    let mut leaves: Vec<(usize, &Value, String)> = Vec::new();
    let mut nested: Vec<(usize, &Value)> = Vec::new();
    for (index, entry) in children.iter().enumerate() {
        if entry["value"].is_array() {
            nested.push((index, entry));
        } else {
            leaves.push((index, entry, leaf(&entry["value"])));
        }
    }
    let mut body = col().flex_none().w_full().when(depth > 0, |b| {
        b.ml(s.p(6.)).pl(s.p(8.)).border_l_1().border_color(s.grid)
    });
    if !leaves.is_empty() {
        if two_col {
            for pair in leaves.chunks(2) {
                let mut r = row().w_full().flex_none().gap(s.p(24.));
                for &(idx, entry, ref val) in pair {
                    let key = seed.wrapping_mul(67).wrapping_add(idx);
                    r = r.child(leaf_row(
                        ("pd-field", key),
                        entry,
                        s,
                        mono,
                        val.clone(),
                        true,
                    ));
                }
                if pair.len() == 1 {
                    r = r.child(div().flex_1().min_w_0());
                }
                body = body.child(r);
            }
        } else {
            for (idx, entry, val) in leaves {
                let key = seed.wrapping_mul(67).wrapping_add(idx);
                body = body.child(leaf_row(("pd-field", key), entry, s, mono, val, false));
            }
        }
    }
    for (idx, child) in nested {
        let next_seed = seed.wrapping_mul(31).wrapping_add(idx + 1);
        body = body.child(
            div()
                .id(("pd-object", next_seed))
                .flex_none()
                .w_full()
                .child(inspector(child, s, depth + 1, mono, two_col, next_seed)),
        );
    }
    group.child(body)
}

impl Desktop {
    pub(in crate::desktop) fn pd_options(&self, stacked: bool, cx: &Context<Self>) -> Div {
        let s = self.skin;
        let follow = self.prefs.flag("pdFollowRecording");
        let hide = self.pd.hide_crc;
        let auto = self.pd.autoscroll;
        if stacked {
            return col()
                .items_start()
                .gap(s.p(10.))
                .child(
                    s.toggle("crc", self.t("hideGoodCrc"), hide)
                        .tooltip(tip(self.t("goodCrcHint")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pd.hide_crc = !hide;
                            this.filter_pd(this.pd.filter.clone(), cx);
                        })),
                )
                .child(
                    s.toggle("auto", self.t("autoscroll"), auto)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pd.autoscroll = !auto;
                            if !auto && !this.pd.visible.is_empty() {
                                this.pd.scroll.scroll_to_item(
                                    this.pd.visible.len() - 1,
                                    ScrollStrategy::Bottom,
                                );
                            }
                            cx.notify();
                        })),
                )
                .child(
                    s.toggle("follow", self.t("followRecording"), follow)
                        .tooltip(tip(self.t("followRecordingHelp")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.connection.busy || this.pd.loading {
                                return;
                            }
                            this.set("pdFollowRecording", !follow, cx);
                            this.pd.resume();
                            this.sync_pd_capture();
                        })),
                );
        }
        row()
            .flex_none()
            .gap(s.p(2.))
            .child(
                s.toggle_chip("crc", "", self.t("hideGoodCrc"), hide)
                    .tooltip(tip(self.t("goodCrcHint")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pd.hide_crc = !hide;
                        this.filter_pd(this.pd.filter.clone(), cx);
                    })),
            )
            .child(
                s.toggle_chip("auto", "", self.t("autoscroll"), auto)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pd.autoscroll = !auto;
                        if !auto && !this.pd.visible.is_empty() {
                            this.pd
                                .scroll
                                .scroll_to_item(this.pd.visible.len() - 1, ScrollStrategy::Bottom);
                        }
                        cx.notify();
                    })),
            )
            .child(
                s.toggle_chip("follow", "", self.t("followRecording"), follow)
                    .tooltip(tip(self.t("followRecordingHelp")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.connection.busy || this.pd.loading {
                            return;
                        }
                        this.set("pdFollowRecording", !follow, cx);
                        this.pd.resume();
                        this.sync_pd_capture();
                    })),
            )
    }

    fn pd_toolbar(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let follow = self.prefs.flag("pdFollowRecording");
        let paused = self.pd.frozen.is_some();
        let compact = self.size.width
            < if self.prefs.locale == "en" {
                1220.
            } else {
                1080.
            };
        let mini = self.size.width
            < if self.prefs.locale == "ja" {
                960.
            } else if self.prefs.locale == "en" {
                920.
            } else {
                860.
            };
        let tiny = self.size.width < 540.;
        let record = if follow {
            self.record_button(true, cx)
        } else {
            s.button(
                "pd-pause",
                if paused { "play" } else { "pause" },
                if mini {
                    String::new()
                } else {
                    self.t(if paused { "resume" } else { "pause" })
                },
                Kind::Primary,
            )
            .tooltip(tip(self.t(if paused { "resume" } else { "pause" })))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.pd.frozen.take().is_none() {
                    this.pd.frozen = Some((this.pd.log.len, this.pd.count()));
                } else {
                    this.pd.update_projection();
                }
                cx.notify();
            }))
        };
        let split = self.prefs.flag("pdSplitSide");
        let label = |key| if compact { String::new() } else { self.t(key) };
        let available = !self.files.busy && !self.files.importing;
        let import = available && !self.connection.busy;
        let clear = import && (!follow || !self.recording);
        let export = available && self.pd.count() > 0;
        let mut bar = s
            .toolbar()
            .id("pd-bar")
            .when(tiny, |b| b.px(s.p(5.)).gap(s.p(2.)))
            .child(record)
            .child(
                s.button(
                    "pd-clear",
                    "delete",
                    label("clear"),
                    enabled(clear, Kind::Flat),
                )
                .tooltip(tip(self.t("clear")))
                .when(clear, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.request_clear(true, cx)))
                }),
            )
            .when(!tiny, |b| b.child(s.rule()))
            .child(
                s.button(
                    "pd-export",
                    "arrow-export",
                    label("export"),
                    enabled(export, Kind::Flat),
                )
                .tooltip(tip(self.t("export")))
                .when(export, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.export_data(true, false, cx)))
                }),
            )
            .child(
                s.button(
                    "pd-import",
                    "arrow-download",
                    label("import"),
                    enabled(import, Kind::Flat),
                )
                .tooltip(tip(self.t("import")))
                .when(import, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.pick_import(true, cx)))
                }),
            )
            .when(!tiny, |b| b.child(s.rule()));
        bar = bar
            .child(self.field(
                "pdFilter",
                self.pd.filter.clone(),
                self.t(if compact {
                    "pdFilterCompact"
                } else {
                    "pdFilter"
                }),
                if tiny {
                    104.
                } else if compact {
                    130.
                } else {
                    172.
                },
                cx,
            ))
            .when(!tiny, |b| b.child(s.rule()))
            .when(!mini, |b| b.child(self.pd_options(false, cx)))
            .when(mini, |b| {
                b.child(
                    s.button(
                        "pd-options",
                        "options",
                        "",
                        active(self.panel == Some(Panel::PdOptions)),
                    )
                    .gap(s.p(3.))
                    .px(s.p(6.))
                    .child(s.chevron(self.panel == Some(Panel::PdOptions)))
                    .tooltip(tip(self.t("display")))
                    .flyout(Panel::PdOptions, cx),
                )
            })
            .child(spacer())
            .child(
                s.button(
                    "pd-split",
                    if split {
                        "square-split-horizontal"
                    } else {
                        "square-split-vertical"
                    },
                    "",
                    active(split),
                )
                .tooltip(tip(self.t(if split {
                    "pdSplitBack"
                } else {
                    "pdSplitSide"
                })))
                .on_click(cx.listener(move |this, _, _, cx| this.set("pdSplitSide", !split, cx))),
            )
            .when(!tiny, |b| b.child(s.rule()));
        let counter = if let Some((_, count)) = self.pd.frozen {
            self.t("pdBuffered")
                .replace("{count}", &(self.pd.count() - count).to_string())
        } else {
            self.t("pdCounter")
                .replace("{count}", &self.pd.count().to_string())
        };
        bar.child(
            self.num(counter.clone())
                .id("pd-counter")
                .text_size(s.p(11.5))
                .text_color(s.muted)
                .tooltip(tip(counter))
                .min_w_0()
                .truncate(),
        )
    }

    fn pd_columns(&self, entry: Option<(usize, &PdEvent)>) -> Div {
        let s = self.skin;
        let wall = self.prefs.flag("useSystemTime");
        let width = if self.side_pd() {
            self.size.width * self.pd.split
        } else {
            self.size.width
        };
        let compact = width < 1000.;
        let widths = if compact {
            [
                44.,
                if wall { 102. } else { 88. },
                52.,
                114.,
                28.,
                88.,
                30.,
                34.,
                122.,
            ]
        } else {
            [
                52.,
                if wall { 164. } else { 104. },
                64.,
                156.,
                32.,
                98.,
                36.,
                40.,
                148.,
            ]
        };
        let columns = match entry {
            None => [
                "#".into(),
                self.t(if wall { "pdSystemTime" } else { "pdElapsed" }),
                "SOP".into(),
                "Msg".into(),
                "ID".into(),
                self.t("pdDirection"),
                "Obj".into(),
                "Rev".into(),
                "V/I".into(),
                self.t("pdNote"),
            ],
            Some((index, event)) => {
                let elapsed = event
                    .t
                    .saturating_sub(self.pd.log.origin.unwrap_or_default());
                let time = if wall {
                    let full = system_time(event.t as f64);
                    if compact {
                        full.split(' ').next_back().unwrap_or_default().into()
                    } else {
                        full
                    }
                } else {
                    format!(
                        "{}:{:02}:{:02}.{:03}",
                        elapsed / 3600000,
                        elapsed / 60000 % 60,
                        elapsed / 1000 % 60,
                        elapsed % 1000
                    )
                };
                let text = |v: &Option<String>| v.clone().unwrap_or_default();
                let direction = event
                    .direction
                    .clone()
                    .unwrap_or_else(|| text(&event.role))
                    .replace('→', " → ")
                    .replace('←', " ← ");
                [
                    (index + 1).to_string(),
                    time,
                    text(&event.sop),
                    display_type(&text(&event.msg_type)),
                    text(&event.id),
                    direction,
                    text(&event.obj),
                    text(&event.rev),
                    bus(event),
                    text(&event.summary),
                ]
            }
        };
        let mono = self.mono();
        let is_header = entry.is_none();
        let mut line = row().size_full().px(s.p(8.)).text_size(s.p(if is_header {
            11.
        } else if compact {
            11.5
        } else {
            12.
        }));
        for (i, column) in columns.into_iter().enumerate() {
            // The decoded header and bus readings remain in the detail pane.
            if (width < 730. && i == 8)
                || (width < 610. && matches!(i, 4 | 6 | 7))
                || (width < 530. && i == 2)
            {
                continue;
            }
            let mut cell = div().px(s.p(4.)).truncate();
            if i < widths.len() {
                cell = cell.w(s.p(widths[i])).flex_none();
            } else {
                cell = cell.flex_1().min_w_0();
            }
            if is_header {
                line = line.child(cell.child(column));
                continue;
            }
            if i == 3 {
                let (accent, highlight) = msg_style(&column, s);
                if highlight {
                    line = line.child(
                        cell.flex().items_center().child(
                            s.badge(column.clone(), accent)
                                .id("pd-type")
                                .tooltip(tip(column))
                                .h(s.p(19.))
                                .px(s.p(5.))
                                .text_size(s.p(11.))
                                .max_w_full()
                                .truncate(),
                        ),
                    );
                } else {
                    line = line.child(
                        cell.id("pd-type")
                            .tooltip(tip(column.clone()))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(accent)
                            .child(column),
                    );
                }
                continue;
            }
            if i == 5 {
                if column.is_empty() {
                    line = line.child(cell.text_color(s.faint).child("—"));
                } else {
                    let color = direction_color(&column, s);
                    line = line.child(
                        cell.child(
                            self.num(column)
                                .text_size(s.p(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color)
                                .truncate(),
                        ),
                    );
                }
                continue;
            }
            if matches!(i, 0 | 1 | 2 | 4 | 6 | 7 | 8) {
                let color = match i {
                    0 => s.faint,
                    8 => s.ink,
                    _ => s.muted,
                };
                line = line.child(cell.child(self.num(column).text_color(color).truncate()));
                continue;
            }
            if i == 9 && !column.is_empty() {
                line = line.child(
                    cell.id("pd-summary")
                        .font_family(mono.clone())
                        .font_features(tabular_features())
                        .text_color(s.ink)
                        .tooltip(tip(column.clone()))
                        .child(column),
                );
            } else {
                line = line.child(cell.text_color(s.ink).child(column));
            }
        }
        line
    }

    fn pd_row(&self, position: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let index = self.pd.visible[position];
        let event = &self.pd.log.get(index).event;
        let selected = self.pd.selected == Some(index);
        let base = row()
            .id(("pd-row", index))
            .h(s.p(if self.size.height < 480. { 24. } else { 26. }))
            .w_full()
            .border_b_1()
            .border_color(s.grid);
        if event.divider {
            return base.bg(s.chrome).justify_center().child(
                self.num(format!(
                    "{}   {}",
                    system_time(event.t as f64),
                    self.t("pdDisconnected")
                ))
                .text_size(s.p(11.))
                .text_color(s.muted),
            );
        }
        base.cursor_pointer()
            .bg(if selected { s.tint } else { s.panel })
            .when(!selected, |b| b.hover(move |b| b.bg(s.hover)))
            .child(self.pd_columns(Some((position, event))))
            .on_click(cx.listener(move |this, _, _, cx| this.select_pd(index, cx)))
    }

    fn pd_detail(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mono = self.mono();
        let detail_width = if self.side_pd() {
            self.size.width * (1. - self.pd.split)
        } else {
            self.size.width
        };
        let two_col = detail_width >= 760.;
        let pane = s.dock_panel().relative().flex_1().min_h_0().min_w_0();
        let Some(index) = self.pd.selected else {
            return pane.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .text_center()
                    .gap(s.p(4.))
                    .px(s.p(16.))
                    .child(
                        div()
                            .text_size(s.p(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(s.muted)
                            .child(self.t("selectMessage")),
                    )
                    .when(
                        self.side_pd() || (self.size.height - 130.) * (1. - self.pd.split) > 90.,
                        |b| {
                            b.child(
                                div()
                                    .text_size(s.p(12.))
                                    .text_color(s.faint)
                                    .child(self.t("selectMessageHint")),
                            )
                        },
                    ),
            );
        };
        let item = self.pd.log.get(index);
        let raw = wire_bytes(item.event.bytes.as_deref().unwrap_or_default())
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        let copy = if raw.is_empty() {
            self.pd
                .detail
                .as_ref()
                .map(Value::to_string)
                .unwrap_or_else(|| item.event.summary.clone().unwrap_or_default())
        } else {
            raw.clone()
        };
        let direction = item
            .event
            .direction
            .clone()
            .or_else(|| item.event.role.clone())
            .unwrap_or_default()
            .replace('→', " → ")
            .replace('←', " ← ");
        let header = row()
            .flex_none()
            .min_h(s.p(34.))
            .px(s.p(14.))
            .py(s.p(4.))
            .gap(s.p(10.))
            .bg(s.panel)
            .border_b_1()
            .border_color(s.grid)
            .child(
                div()
                    .text_size(s.p(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(s.ink)
                    .child(item.event.msg_type.clone().unwrap_or_default()),
            )
            .when(!direction.is_empty(), |b| {
                let color = direction_color(&direction, s);
                b.child(
                    self.num(direction)
                        .text_size(s.p(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color),
                )
            })
            .when(
                item.event.vbus.is_some() || item.event.ibus.is_some(),
                |b| {
                    b.child(
                        self.num(bus(&item.event))
                            .text_size(s.p(11.5))
                            .text_color(s.muted),
                    )
                },
            )
            .child(spacer())
            .child(
                s.button(
                    "copy-pd",
                    "square-multiple",
                    self.t("copy"),
                    enabled(!copy.is_empty(), Kind::Flat),
                )
                .h(s.p(24.))
                .px(s.p(7.))
                .text_size(s.p(11.5))
                .text_color(s.muted)
                .when(!copy.is_empty(), |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_text(copy.clone(), cx);
                    }))
                }),
            );
        let mut body = col()
            .id(("pd-detail", index))
            .overflow_y_scroll()
            .track_scroll(&self.pd.detail_scroll)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .px(s.p(12.))
            .py(s.p(6.))
            .gap(s.p(4.));
        if !raw.is_empty() {
            body = body.child(
                row()
                    .flex_none()
                    .gap(s.p(10.))
                    .px(s.p(10.))
                    .py(s.p(5.))
                    .rounded(s.p(5.))
                    .bg(s.plot_bg)
                    .child(s.section_label("RAW").text_color(s.faint))
                    .child(
                        self.num(raw)
                            .flex_1()
                            .min_w_0()
                            .text_size(s.p(11.5))
                            .text_color(s.muted),
                    ),
            );
        }
        if let Some(tree) = &self.pd.detail {
            body = body.child(inspector(tree, s, 0, &mono, two_col, 1));
        } else {
            body = body.child(
                s.label(
                    item.event
                        .summary
                        .clone()
                        .unwrap_or_else(|| self.t("noDecodeResult")),
                )
                .px(s.p(6.))
                .py(s.p(4.)),
            );
        }
        pane.child(header).child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(body)
                .child(s.scrollbar(&self.pd.detail_scroll, cx)),
        )
    }

    fn side_pd(&self) -> bool {
        self.prefs.flag("pdSplitSide") && self.size.width >= 1400.
    }

    pub(in crate::desktop) fn resize_pd(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((start, split)) = self.pd.resize_start else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.pd.resize_start = None;
            return;
        }
        let size = self.pd.body.get().size;
        let delta = event.position - start;
        self.pd.split = if self.side_pd() {
            (split + f32::from(delta.x) / f32::from(size.width).max(1.)).clamp(0.48, 0.75)
        } else {
            (split + f32::from(delta.y) / f32::from(size.height).max(1.)).clamp(0.25, 0.80)
        };
        cx.notify();
    }

    pub(in crate::desktop) fn pd_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let side = self.side_pd();
        let tall = side || (self.size.height - 120.) * self.pd.split > 130.;
        let mut list = s
            .dock_panel()
            .relative()
            .flex_none()
            .min_h_0()
            .min_w_0()
            .when(side, |b| b.h_full().w(relative(self.pd.split)))
            .when(!side, |b| b.w_full().h(relative(self.pd.split)))
            .child(
                div()
                    .h(s.p(26.))
                    .flex_none()
                    .border_b_1()
                    .border_color(s.line)
                    .bg(s.panel)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(s.muted)
                    .child(self.pd_columns(None)),
            );
        list = if self.pd.visible.is_empty() {
            list.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(s.p(4.))
                    .px(s.p(16.))
                    .text_center()
                    .child(
                        div()
                            .text_size(s.p(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(s.muted)
                            .child(self.t(if self.pd.count() == 0 {
                                "waitingPd"
                            } else {
                                "optionSearchEmpty"
                            })),
                    )
                    .when(tall && self.pd.count() == 0, |b| {
                        b.child(
                            div()
                                .text_size(s.p(12.))
                                .text_color(s.faint)
                                .child(self.t("waitingPdHint")),
                        )
                    }),
            )
        } else {
            list.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            "messages",
                            self.pd.visible.len(),
                            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                                range.map(|i| this.pd_row(i, cx)).collect()
                            }),
                        )
                        .track_scroll(&self.pd.scroll)
                        .flex_1()
                        .min_h_0(),
                    )
                    .child(s.scrollbar(&self.pd.scroll.0.borrow().base_handle, cx)),
            )
        };
        let hit = s.p(if self.size.height < 480. { 6. } else { 12. });
        let splitter = row()
            .id("splitter")
            .group("splitter")
            .relative()
            .flex_none()
            .justify_center()
            .bg(s.panel)
            .when(side, |b| {
                b.w(hit).h_full().cursor(CursorStyle::ResizeColumn)
            })
            .when(!side, |b| b.h(hit).w_full().cursor(CursorStyle::ResizeRow))
            .child(
                div()
                    .absolute()
                    .when(side, |b| b.top_0().bottom_0().w(px(1.)))
                    .when(!side, |b| b.left_0().right_0().h(px(1.)))
                    .bg(s.line)
                    .group_hover("splitter", move |b| b.bg(s.hot.opacity(0.45))),
            )
            .child(
                div()
                    .rounded_full()
                    .bg(s.faint.opacity(0.55))
                    .when(side, |b| b.w(s.p(3.)).h(s.p(38.)))
                    .when(!side, |b| b.w(s.p(38.)).h(s.p(3.)))
                    .group_hover("splitter", move |b| b.bg(s.hot)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.pd.resize_start = Some((event.position, this.pd.split));
                }),
            );
        col()
            .flex_1()
            .min_h_0()
            .bg(s.panel)
            .child(self.pd_toolbar(cx))
            .when(self.pd.full(), |b| {
                b.child(
                    row()
                        .flex_none()
                        .px(s.p(12.))
                        .py(s.p(5.))
                        .bg(s.danger.opacity(if s.dark { 0.12 } else { 0.08 }))
                        .text_size(s.p(12.))
                        .text_color(s.danger)
                        .child(self.t("pdCaptureFull")),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(!side, |b| b.flex_col())
                    .child(measure_bounds(self.pd.body.clone()))
                    .child(list)
                    .child(splitter)
                    .child(self.pd_detail(cx)),
            )
    }
}
