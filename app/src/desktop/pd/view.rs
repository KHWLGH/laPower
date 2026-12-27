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

fn wire_bytes(report: &[u8]) -> &[u8] {
    if let [0xfe, count, _, payload @ ..] = report {
        return &payload[..usize::from(count.saturating_sub(1)).min(payload.len())];
    }
    report
}

fn table(node: &Value, s: Skin, depth: usize, mono: &SharedString) -> Div {
    let mut group = col().gap(s.p(6.)).flex_none().mb(s.p(8.));
    let name = node["field"].as_str().unwrap_or("");
    let quick = node["quick_pdo"]
        .as_str()
        .or_else(|| node["quick_rdo"].as_str())
        .unwrap_or("");
    let raw = bits(node["raw"].as_str().filter(|s| s.len() <= 64).unwrap_or(""));
    if depth > 0 {
        group = group.child(
            row()
                .gap(s.p(11.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                )
                .child(div().text_color(s.good).child(quick.to_owned()))
                .child(s.label(raw)),
        );
    }
    let Some(children) = node["value"].as_array() else {
        return group.child(leaf(&node["value"]));
    };
    let mut cells = row().flex_wrap().gap(s.p(5.));
    let mut nested = Vec::new();
    let mut fields = 0;
    for (index, entry) in children.iter().enumerate() {
        let heading = entry["field"].as_str().unwrap_or_default();
        let value = if entry["value"].is_array() {
            nested.push(entry);
            if entry["raw"].as_str().is_some_and(|s| s.len() > 64) {
                continue;
            }
            bits(entry["raw"].as_str().unwrap_or(""))
        } else {
            leaf(&entry["value"])
        };
        let raw = bits(entry["raw"].as_str().unwrap_or(""));
        let loc = entry["bit_loc"]
            .as_array()
            .filter(|v| v.len() == 2)
            .map(|v| format!("{}:{}", v[0], v[1]))
            .unwrap_or_default();
        fields += 1;
        cells = cells.child(
            col()
                .id(("pd-field", index))
                .flex_none()
                .font_family(mono.clone())
                .border_1()
                .border_color(s.line)
                .rounded(s.p(6.))
                .overflow_hidden()
                .max_w(s.p(420.))
                .tooltip(tip(format!("{loc}   {raw}")))
                .child(
                    div()
                        .bg(s.colors[depth % 4].opacity(0.11))
                        .text_color(s.colors[depth % 4])
                        .px(s.p(8.))
                        .py(s.p(4.))
                        .child(heading.to_owned()),
                )
                .child(div().px(s.p(8.)).py(s.p(5.)).child(value)),
        );
    }
    if fields > 0 {
        group = group.child(cells);
    }
    for (index, child) in nested.into_iter().enumerate() {
        group = group.child(div().id(("pd-object", index)).flex_none().child(table(
            child,
            s,
            depth + 1,
            mono,
        )));
    }
    group
}

impl Desktop {
    pub(in crate::desktop) fn pd_options(&self, stacked: bool, cx: &Context<Self>) -> Div {
        let s = self.skin;
        let follow = self.prefs.flag("pdFollowRecording");
        let hide = self.pd.hide_crc;
        let auto = self.pd.autoscroll;
        row()
            .gap(s.p(12.))
            .when(stacked, |b| b.flex_col().items_start())
            .when(!stacked, |b| b.ml(s.p(6.)).flex_none())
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
                            this.pd
                                .scroll
                                .scroll_to_item(this.pd.visible.len() - 1, ScrollStrategy::Bottom);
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
            )
    }

    fn pd_toolbar(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let follow = self.prefs.flag("pdFollowRecording");
        let paused = self.pd.frozen.is_some();
        let compact = self.size.width
            < if self.prefs.locale == "en" {
                1250.
            } else {
                1100.
            };
        let mini = self.size.width
            < if self.prefs.locale == "ja" {
                950.
            } else {
                890.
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
            );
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
                    107.
                } else if compact {
                    133.
                } else {
                    185.
                },
                cx,
            ))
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
                    .px(s.p(5.))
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
            );
        let counter = if let Some((_, count)) = self.pd.frozen {
            self.t("pdBuffered")
                .replace("{count}", &(self.pd.count() - count).to_string())
        } else {
            self.t("pdCounter")
                .replace("{count}", &self.pd.count().to_string())
        };
        bar.child(
            s.label(counter.clone())
                .id("pd-counter")
                .tooltip(tip(counter))
                .min_w_0()
                .truncate(),
        )
    }

    fn pd_columns(&self, entry: Option<(usize, &PdEvent)>) -> Div {
        let s = self.skin;
        let wall = self.prefs.flag("useSystemTime");
        let inner = self.size.width - self.pd_gutter() * 2.;
        let width = if self.side_pd() {
            inner * self.pd.split
        } else {
            inner
        };
        let compact = width < 1000.;
        let widths = if compact {
            [
                46.,
                if wall { 104. } else { 91. },
                54.,
                122.,
                28.,
                88.,
                32.,
                35.,
                119.,
            ]
        } else {
            [
                58.,
                if wall { 170. } else { 108. },
                73.,
                197.,
                33.,
                107.,
                38.,
                43.,
                149.,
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
                let text = |s: &Option<String>| s.clone().unwrap_or_default();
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
        let mut line = row()
            .size_full()
            .px(s.p(5.))
            .text_size(s.p(if compact { 11.5 } else { 12.5 }))
            .font_family(self.mono());
        for (i, column) in columns.into_iter().enumerate() {
            // The decoded header and bus readings remain in the detail pane.
            if (width < 730. && i == 8)
                || (width < 610. && matches!(i, 4 | 6 | 7))
                || (width < 530. && i == 2)
            {
                continue;
            }
            let mut cell = div().px(s.p(5.)).truncate();
            if i < widths.len() {
                cell = cell.w(s.p(widths[i])).flex_none();
            } else {
                cell = cell.flex_1();
            }
            if entry.is_some() {
                if i == 3 {
                    let accent = match column.as_str() {
                        "Request" | "EPR Request" => s.hot,
                        "Reject" | "Soft Reset" => s.danger,
                        "Accept" | "PS RDY" => s.good,
                        "Source Cap" | "EPR Src Cap" => s.colors[0],
                        _ => s.text,
                    };
                    line = line.child(
                        cell.flex().items_center().child(
                            s.badge(column.clone(), accent)
                                .id("pd-type")
                                .tooltip(tip(column))
                                .h(s.p(20.))
                                .px(s.p(6.))
                                .max_w_full()
                                .truncate(),
                        ),
                    );
                    continue;
                } else if matches!(i, 0 | 1 | 5) {
                    cell = cell.text_color(s.muted);
                }
            }
            if i == 9 && !column.is_empty() && entry.is_some() {
                line = line.child(
                    cell.id("pd-summary")
                        .tooltip(tip(column.clone()))
                        .child(column),
                );
            } else {
                line = line.child(cell.child(column));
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
            .h(s.p(if self.size.height < 480. { 25. } else { 29. }))
            .w_full()
            .border_b_1()
            .border_color(s.grid);
        if event.divider {
            return base.bg(s.bg).justify_center().child(s.label(format!(
                "{}   {}",
                system_time(event.t as f64),
                self.t("pdDisconnected")
            )));
        }
        let color = if selected {
            s.tint
        } else if position.is_multiple_of(2) {
            s.raised
        } else {
            s.panel
        };
        base.cursor_pointer()
            .relative()
            .bg(color)
            .when(selected, |b| {
                b.child(div().absolute().left_0().h_full().w(s.p(3.)).bg(s.hot))
            })
            .when(!selected, |b| b.hover(move |b| b.bg(s.hover)))
            .child(self.pd_columns(Some((position, event))))
            .on_click(cx.listener(move |this, _, _, cx| this.select_pd(index, cx)))
    }

    fn pd_detail(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let compact = self.size.height < 480. && !self.side_pd();
        let mut detail = s
            .card()
            .id(("pd-detail", self.pd.selected.unwrap_or(usize::MAX)))
            .overflow_y_scroll()
            .track_scroll(&self.pd.detail_scroll)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(s.p(if compact { 5. } else { 10. }))
            .p(s.p(if compact { 6. } else { 15. }));
        if let Some(index) = self.pd.selected {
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
            detail = detail.child(
                row()
                    .flex_wrap()
                    .gap(s.p(11.))
                    .flex_none()
                    .child(s.heading(item.event.msg_type.clone().unwrap_or_default()))
                    .when(
                        item.event.vbus.is_some() || item.event.ibus.is_some(),
                        |b| b.child(s.badge(bus(&item.event), s.good).font_family(self.mono())),
                    )
                    .child(spacer())
                    .child(
                        s.button(
                            "copy-pd",
                            "square-multiple",
                            self.t("copy"),
                            enabled(!copy.is_empty(), Kind::Plain),
                        )
                        .when(!copy.is_empty(), |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_text(copy.clone(), cx);
                            }))
                        }),
                    ),
            );
            if !raw.is_empty() {
                detail = detail.child(
                    s.label(raw)
                        .font_family(self.mono())
                        .flex_none()
                        .bg(s.panel)
                        .rounded(s.p(6.))
                        .px(s.p(10.))
                        .py(s.p(7.)),
                );
            }
            if let Some(tree) = &self.pd.detail {
                detail = detail.child(table(tree, s, 0, &self.mono()));
            } else {
                detail = detail.child(
                    item.event
                        .summary
                        .clone()
                        .unwrap_or_else(|| self.t("noDecodeResult")),
                );
            }
        } else {
            detail = detail
                .justify_center()
                .items_center()
                .text_center()
                .gap(s.p(6.))
                .child(s.heading(self.t("selectMessage")))
                .when(
                    self.side_pd() || (self.size.height - 157.) * (1. - self.pd.split) > 96.,
                    |b| b.child(s.label(self.t("selectMessageHint"))),
                );
        }
        detail
    }

    fn pd_gutter(&self) -> f32 {
        if self.size.height < 480. {
            5.
        } else {
            12.
        }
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
            (split + f32::from(delta.y) / f32::from(size.height).max(1.)).clamp(0.25, 0.8)
        };
        cx.notify();
    }

    pub(in crate::desktop) fn pd_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let side = self.side_pd();
        let tall = side || (self.size.height - 157.) * self.pd.split > 144.;
        let mut list = s
            .card()
            .flex_none()
            .min_h_0()
            .min_w_0()
            .when(side, |b| b.h_full().w(relative(self.pd.split)))
            .when(!side, |b| b.w_full().h(relative(self.pd.split)))
            .child(
                div()
                    .h(s.p(if self.size.height < 480. { 25. } else { 33. }))
                    .flex_none()
                    .border_b_1()
                    .border_color(s.line)
                    .bg(s.panel)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(s.muted)
                    .child(self.pd_columns(None)),
            );
        list = if self.pd.visible.is_empty() {
            list.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(s.p(8.))
                    .px(s.p(14.))
                    .text_center()
                    .when(tall, |b| b.child(s.empty_icon("flash")))
                    .child(s.heading(self.t(if self.pd.count() == 0 {
                        "waitingPd"
                    } else {
                        "optionSearchEmpty"
                    })))
                    .when(tall && self.pd.count() == 0, |b| {
                        b.child(s.label(self.t("waitingPdHint")))
                    }),
            )
        } else {
            list.child(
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
            .child(s.scrollbar(&self.pd.scroll.0.borrow().base_handle, cx))
        };
        let gutter = s.p(self.pd_gutter());
        let splitter = row()
            .id("splitter")
            .group("splitter")
            .flex_none()
            .justify_center()
            .when(side, |b| {
                b.w(gutter).h_full().cursor(CursorStyle::ResizeColumn)
            })
            .when(!side, |b| {
                b.h(gutter).w_full().cursor(CursorStyle::ResizeRow)
            })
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
            .child(self.pd_toolbar(cx))
            .when(self.pd.full(), |b| {
                b.child(
                    div()
                        .px(gutter)
                        .pt(s.p(6.))
                        .text_color(s.danger)
                        .child(self.t("pdCaptureFull")),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .m(gutter)
                    .min_h_0()
                    .min_w_0()
                    .when(!side, |b| b.flex_col())
                    .child(measure_bounds(self.pd.body.clone()))
                    .child(list)
                    .child(splitter)
                    .child(self.pd_detail(cx))
                    .child(s.scrollbar(&self.pd.detail_scroll, cx)),
            )
    }
}
