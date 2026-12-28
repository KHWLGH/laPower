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

#[derive(Clone, Copy)]
enum TableTone {
    Cyan,
    Blue,
    Green,
}

impl TableTone {
    fn colors(self, dark: bool) -> (Hsla, Hsla) {
        match (self, dark) {
            (Self::Cyan, false) => (rgb(0xa6e9ed).into(), rgb(0x00666d).into()),
            (Self::Cyan, true) => (rgb(0x0a4f55).into(), rgb(0xa6e9ed).into()),
            (Self::Blue, false) => (rgb(0xa9d3f2).into(), rgb(0x004377).into()),
            (Self::Blue, true) => (rgb(0x0c3f6b).into(), rgb(0xa9d3f2).into()),
            (Self::Green, false) => (rgb(0x9fd89f).into(), rgb(0x094509).into()),
            (Self::Green, true) => (rgb(0x114515).into(), rgb(0x9fd89f).into()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoleTone {
    None,
    Source,
    Sink,
    Plug,
}

impl RoleTone {
    fn colors(self, dark: bool) -> Option<(Hsla, Hsla)> {
        match (self, dark) {
            (Self::None, _) => None,
            (Self::Source, false) => Some((rgb(0xcecccb).into(), rgb(0x343231).into())),
            (Self::Source, true) => Some((rgb(0x363433).into(), rgb(0xcecccb).into())),
            (Self::Sink, false) => Some((rgb(0x9abfdc).into(), rgb(0x002c4e).into())),
            (Self::Sink, true) => Some((rgb(0x0b3152).into(), rgb(0x9abfdc).into())),
            (Self::Plug, false) => Some((rgb(0xc6b1de).into(), rgb(0x341a51).into())),
            (Self::Plug, true) => Some((rgb(0x341a51).into(), rgb(0xc6b1de).into())),
        }
    }
}

struct TableCell {
    label: String,
    value: String,
    role: RoleTone,
    tooltip: Option<String>,
}

struct ObjectTable {
    title: String,
    chip: String,
    hex: String,
    fields: Vec<TableCell>,
}

fn children_of(meta: &Value) -> &[Value] {
    meta["value"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn find_child<'a>(meta: &'a Value, name: &str) -> Option<&'a Value> {
    children_of(meta)
        .iter()
        .find(|child| child["field"].as_str() == Some(name))
}

fn format_cell_value(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(b) => if *b { "1" } else { "0" }.into(),
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

fn cell_tooltip(entry: &Value, full_name: &str, value: &str) -> Option<String> {
    let loc = bit_range(entry);
    let raw = bits(
        entry["raw"]
            .as_str()
            .filter(|v| v.len() <= 64)
            .unwrap_or(""),
    );
    match (loc.is_empty(), raw.is_empty()) {
        (false, false) => Some(format!("{full_name}  {loc}  {raw}")),
        (false, true) => Some(format!("{full_name}  {loc}")),
        (true, false) => Some(format!("{full_name}  {raw}")),
        (true, true) => (!full_name.is_empty()).then(|| format!("{full_name}: {value}")),
    }
}

fn header_short_label(field: &str) -> &str {
    match field {
        "Number of Data Objects" => "Objects",
        "MessageID" => "Msg ID",
        "Port Power Role" => "Power Role",
        "Specification Revision" => "Spec Rev",
        "Port Data Role" => "Data Role",
        "Message Type" => "Msg Type",
        _ => field,
    }
}

fn role_tone_for(field: &str, value: &str) -> RoleTone {
    match field {
        "Port Power Role" => match value {
            "Source" => RoleTone::Source,
            "Sink" => RoleTone::Sink,
            _ => RoleTone::None,
        },
        "Cable Plug" => {
            if value.contains("Plug") || value == "1" {
                RoleTone::Plug
            } else {
                RoleTone::None
            }
        }
        _ => RoleTone::None,
    }
}

fn hex_words(event: &PdEvent, meta: Option<&Value>) -> Vec<TableCell> {
    let wire = wire_bytes(event.bytes.as_deref().unwrap_or_default());
    let mut words: Vec<(String, String)> = Vec::new();
    if wire.len() >= 2 {
        let header = u16::from_le_bytes([wire[0], wire[1]]);
        words.push(("Msg Header".into(), format!("0x{header:04X}")));
        let extended = (header & 0x8000) != 0;
        let mut i = 2;
        if extended && wire.len() >= 4 {
            let ext = u16::from_le_bytes([wire[2], wire[3]]);
            words.push(("Ext Header".into(), format!("0x{ext:04X}")));
            i = 4;
        }
        let mut n = 0;
        while i + 3 < wire.len() {
            let word = u32::from_le_bytes([wire[i], wire[i + 1], wire[i + 2], wire[i + 3]]);
            words.push((format!("Data Object {n}"), format!("0x{word:08X}")));
            i += 4;
            n += 1;
        }
        if i < wire.len() {
            let leftover = wire.len() - i;
            let mut rem = 0_u64;
            for (b, &byte) in wire[i..].iter().enumerate() {
                rem |= u64::from(byte) << (8 * b);
            }
            words.push((
                "Data".into(),
                format!("0x{rem:0width$X}", width = leftover * 2),
            ));
        }
    } else if let Some(meta) = meta {
        if let Some(header) = find_child(meta, "Message Header") {
            let hex = bits(header["raw"].as_str().unwrap_or(""));
            if !hex.is_empty() {
                words.push(("Msg Header".into(), hex));
            }
        }
        if let Some(ext) = find_child(meta, "Extended Message Header") {
            let hex = bits(ext["raw"].as_str().unwrap_or(""));
            if !hex.is_empty() {
                words.push(("Ext Header".into(), hex));
            }
        }
        if let Some(objects) =
            find_child(meta, "Data Objects").or_else(|| find_child(meta, "Data Block"))
        {
            for (n, child) in children_of(objects).iter().enumerate() {
                let hex = bits(child["raw"].as_str().unwrap_or(""));
                if !hex.is_empty() {
                    let label = child["field"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("Data Object {n}"));
                    words.push((label, hex));
                }
            }
        }
    }
    if words.is_empty() {
        return Vec::new();
    }
    let sop = event
        .sop
        .clone()
        .or_else(|| {
            meta.and_then(|m| find_child(m, "SOP*").or_else(|| find_child(m, "SOP")))
                .and_then(|n| n["value"].as_str().map(str::to_owned))
        })
        .unwrap_or_else(|| "?".into());
    let mut cells = Vec::with_capacity(words.len() + 1);
    cells.push(TableCell {
        label: "SOP*".into(),
        value: sop,
        role: RoleTone::None,
        tooltip: None,
    });
    for (label, hex) in words {
        cells.push(TableCell {
            label,
            value: hex,
            role: RoleTone::None,
            tooltip: None,
        });
    }
    cells
}

fn header_fields(meta: &Value, key: &str, short_labels: bool) -> Vec<TableCell> {
    let Some(header) = find_child(meta, key) else {
        return Vec::new();
    };
    let mut fields = Vec::new();
    for child in children_of(header) {
        let full = child["field"].as_str().unwrap_or_default();
        if full == "Reserved" || child["value"].is_array() {
            continue;
        }
        let value = format_cell_value(&child["value"]);
        let label = if short_labels {
            header_short_label(full)
        } else {
            full
        };
        let tooltip = cell_tooltip(child, full, &value);
        let role = role_tone_for(full, &value);
        fields.push(TableCell {
            label: label.to_owned(),
            value,
            role,
            tooltip,
        });
    }
    fields
}

fn object_chip(obj: &Value) -> String {
    let supply = find_child(obj, "Supply Type")
        .and_then(|c| c["value"].as_str())
        .unwrap_or("");
    if let Some(quick_pdo) = obj["quick_pdo"].as_str() {
        let stripped = ["EF ", "EA ", "SA ", "EB ", "EV ", "F ", "B ", "V ", "P "]
            .iter()
            .find_map(|prefix| quick_pdo.strip_prefix(prefix))
            .unwrap_or(quick_pdo);
        let rest = stripped.replace('@', ",");
        return if supply.is_empty() {
            rest
        } else {
            format!("{rest} {supply}")
        };
    }
    if let Some(quick_rdo) = obj["quick_rdo"].as_str() {
        return if supply.is_empty() {
            quick_rdo.to_owned()
        } else {
            format!("{quick_rdo} {supply}")
        };
    }
    String::new()
}

fn flatten_object_tables(objs: &[Value], prefix: &str, out: &mut Vec<ObjectTable>) {
    for (i, obj) in objs.iter().enumerate() {
        let mut fields = Vec::new();
        let mut nested = Vec::new();
        for child in children_of(obj) {
            let full = child["field"].as_str().unwrap_or_default();
            if full == "Reserved" {
                continue;
            }
            if child["value"].is_array() {
                nested.push(child.clone());
            } else {
                let value = format_cell_value(&child["value"]);
                let tooltip = cell_tooltip(child, full, &value);
                fields.push(TableCell {
                    label: full.to_owned(),
                    value,
                    role: RoleTone::None,
                    tooltip,
                });
            }
        }
        let own = obj["field"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Object {}", i + 1));
        let title = if prefix.is_empty() {
            own
        } else {
            format!("{prefix} / {own}")
        };
        let hex = bits(obj["raw"].as_str().filter(|v| v.len() <= 64).unwrap_or(""));
        let chip = object_chip(obj);
        if !fields.is_empty() || !chip.is_empty() || !hex.is_empty() {
            out.push(ObjectTable {
                title: title.clone(),
                chip,
                hex,
                fields,
            });
        }
        if !nested.is_empty() {
            flatten_object_tables(&nested, &title, out);
        }
    }
}

fn object_tables(meta: &Value) -> Vec<ObjectTable> {
    let Some(objects) = find_child(meta, "Data Objects").or_else(|| find_child(meta, "Data Block"))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    flatten_object_tables(children_of(objects), "", &mut out);
    out
}

fn kv_table(
    id_prefix: &'static str,
    seed: usize,
    cells: &[TableCell],
    tone: TableTone,
    s: Skin,
    mono: &SharedString,
) -> Div {
    let (head_bg, head_fg) = tone.colors(s.dark);
    let border = s.line_strong;
    let mut table = row()
        .flex_none()
        .items_stretch()
        .border_1()
        .border_color(border)
        .bg(s.panel)
        .font_family(mono.clone())
        .font_features(tabular_features())
        .text_size(s.p(11.))
        .line_height(s.p(14.));
    for (col_idx, cell) in cells.iter().enumerate() {
        let role_colors = cell.role.colors(s.dark);
        let cell_id = (id_prefix, seed.wrapping_mul(67).wrapping_add(col_idx));
        let mut column = col()
            .id(cell_id)
            .flex_none()
            .when(col_idx > 0, |b| b.border_l_1().border_color(border))
            .when_some(cell.tooltip.clone(), |b, text| b.tooltip(tip(text)))
            .child(
                div()
                    .w_full()
                    .px(s.p(5.))
                    .py(s.p(2.5))
                    .bg(head_bg)
                    .text_color(head_fg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .border_b_1()
                    .border_color(border)
                    .child(cell.label.clone()),
            );
        let mut value_cell = div()
            .w_full()
            .px(s.p(5.))
            .py(s.p(2.5))
            .whitespace_nowrap()
            .text_color(s.ink)
            .child(if cell.value.is_empty() {
                " ".to_owned()
            } else {
                cell.value.clone()
            });
        if let Some((bg, fg)) = role_colors {
            value_cell = value_cell
                .bg(bg)
                .text_color(fg)
                .font_weight(FontWeight::SEMIBOLD);
        }
        column = column.child(value_cell);
        table = table.child(column);
    }
    table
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
                            if !auto && !this.pd.visible.rows.is_empty() {
                                this.pd.scroll.scroll_to_end();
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
                        if !auto && !this.pd.visible.rows.is_empty() {
                            this.pd.scroll.scroll_to_end();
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

    fn pd_col_widths(&self) -> [f32; 9] {
        let wall = self.prefs.flag("useSystemTime");
        [
            44.,
            if wall { 188. } else { 96. },
            56.,
            128.,
            30.,
            136.,
            34.,
            36.,
            132.,
        ]
    }

    fn pd_min_table_width(&self) -> f32 {
        let fixed: f32 = self.pd_col_widths().into_iter().sum();
        fixed + 16. + 220.
    }

    fn pd_columns(&self, entry: Option<(usize, &PdEvent)>) -> Div {
        let s = self.skin;
        let wall = self.prefs.flag("useSystemTime");
        let widths = self.pd_col_widths();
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
            Some((number, event)) => {
                let elapsed = event
                    .t
                    .saturating_sub(self.pd.log.origin.unwrap_or_default());
                let time = if wall {
                    system_time(event.t as f64)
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
                    number.to_string(),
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
        let mut line = row()
            .w_full()
            .min_w_0()
            .px(s.p(8.))
            .when(is_header, |b| b.h_full().text_size(s.p(11.)))
            .when(!is_header, |b| b.py(s.p(3.)).text_size(s.p(12.)));
        for (i, column) in columns.into_iter().enumerate() {
            let cell = if i < widths.len() {
                let base = div().px(s.p(4.)).w(s.p(widths[i])).flex_none();
                if i == 5 && !is_header {
                    base.whitespace_nowrap()
                } else {
                    base.truncate()
                }
            } else if is_header {
                div().px(s.p(4.)).flex_1().min_w(s.p(140.)).truncate()
            } else {
                div()
                    .px(s.p(4.))
                    .flex_1()
                    .min_w(s.p(140.))
                    .line_height(s.p(16.))
            };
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
                                .whitespace_nowrap(),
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
        let item = self.pd.visible.rows[position];
        let index = item.index;
        let event = &self.pd.log.get(index).event;
        let selected = self.pd.selected == Some(index);
        let base = row()
            .id(("pd-row", index))
            .min_h(s.p(if self.size.height < 480. { 24. } else { 26. }))
            .w_full()
            .border_b_1()
            .border_color(s.grid)
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                scroll::shift_scroll_x(&this.pd.h_scroll, event, window, cx);
            }));
        let Some(number) = item.number else {
            return base
                .h(s.p(24.))
                .bg(s.chrome)
                .px(s.p(12.))
                .gap(s.p(10.))
                .child(div().flex_none().w(s.p(28.)).h(px(1.)).bg(s.line))
                .child(
                    self.num(format!(
                        "{}   {}",
                        system_time(event.t as f64),
                        self.t("pdDisconnected")
                    ))
                    .flex_none()
                    .text_size(s.p(11.))
                    .text_color(s.muted),
                )
                .child(div().flex_1().h(px(1.)).bg(s.line));
        };
        base.cursor_pointer()
            .bg(if selected { s.tint } else { s.panel })
            .when(!selected, |b| b.hover(move |b| b.bg(s.hover)))
            .child(self.pd_columns(Some((number.get(), event))))
            .on_click(cx.listener(move |this, _, _, cx| this.select_pd(index, cx)))
    }

    fn pd_detail(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mono = self.mono();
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
        let vi = bus(&item.event);
        let topbar = row()
            .flex_none()
            .min_h(s.p(30.))
            .px(s.p(12.))
            .py(s.p(3.))
            .gap(s.p(10.))
            .bg(s.panel)
            .border_b_1()
            .border_color(s.grid)
            .child(
                div()
                    .text_size(s.p(12.5))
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
            .when(!vi.is_empty(), |b| {
                let hint = self.t("pdBusHint");
                b.child(
                    self.num(format!("V/I  {vi}"))
                        .id("pd-detail-vi")
                        .text_size(s.p(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(s.muted)
                        .when(hint != "pdBusHint", |b| b.tooltip(tip(hint))),
                )
            })
            .child(spacer())
            .child(
                s.button(
                    "copy-pd",
                    "square-multiple",
                    self.t("copy"),
                    enabled(!copy.is_empty(), Kind::Flat),
                )
                .h(s.p(23.))
                .px(s.p(7.))
                .text_size(s.p(11.5))
                .text_color(s.muted)
                .when(!copy.is_empty(), |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.copy_text(copy.clone(), cx);
                    }))
                }),
            );
        let words = hex_words(&item.event, self.pd.detail.as_ref());
        let msg_header = self
            .pd
            .detail
            .as_ref()
            .map(|meta| header_fields(meta, "Message Header", true))
            .unwrap_or_default();
        let ext_header = self
            .pd
            .detail
            .as_ref()
            .map(|meta| header_fields(meta, "Extended Message Header", false))
            .unwrap_or_default();
        let objects = self
            .pd
            .detail
            .as_ref()
            .map(object_tables)
            .unwrap_or_default();
        let has_tables = !words.is_empty()
            || !msg_header.is_empty()
            || !ext_header.is_empty()
            || !objects.is_empty();
        let mut stack = col()
            .flex_none()
            .min_w_full()
            .min_h_full()
            .items_start()
            .gap(s.p(10.))
            .px(s.p(12.))
            .pt(s.p(10.))
            .pb(s.p(16.))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                scroll::shift_scroll_x(&this.pd.detail_scroll, event, window, cx);
            }));
        if has_tables {
            if !words.is_empty() {
                stack = stack.child(kv_table("pd-hex", 0, &words, TableTone::Cyan, s, &mono));
            }
            if !msg_header.is_empty() {
                stack = stack.child(kv_table(
                    "pd-hdr",
                    1,
                    &msg_header,
                    TableTone::Blue,
                    s,
                    &mono,
                ));
            }
            if !ext_header.is_empty() {
                stack = stack.child(
                    col()
                        .flex_none()
                        .items_start()
                        .gap(s.p(4.))
                        .child(
                            div()
                                .text_size(s.p(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(s.muted)
                                .child("Extended Message Header"),
                        )
                        .child(kv_table(
                            "pd-ext",
                            2,
                            &ext_header,
                            TableTone::Blue,
                            s,
                            &mono,
                        )),
                );
            }
            for (obj_idx, obj) in objects.iter().enumerate() {
                let mut block = col().flex_none().items_start().gap(s.p(4.)).child(
                    row()
                        .flex_none()
                        .gap(s.p(8.))
                        .whitespace_nowrap()
                        .child(
                            div()
                                .text_size(s.p(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(s.muted)
                                .child(obj.title.clone()),
                        )
                        .when(!obj.chip.is_empty(), |b| {
                            b.child(
                                self.num(obj.chip.clone())
                                    .text_size(s.p(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(s.ink),
                            )
                        })
                        .when(!obj.hex.is_empty(), |b| {
                            b.child(
                                self.num(obj.hex.clone())
                                    .text_size(s.p(11.5))
                                    .text_color(s.faint),
                            )
                        }),
                );
                if !obj.fields.is_empty() {
                    block = block.child(kv_table(
                        "pd-obj",
                        obj_idx + 10,
                        &obj.fields,
                        TableTone::Green,
                        s,
                        &mono,
                    ));
                }
                stack = stack.child(block);
            }
        } else {
            if !raw.is_empty() {
                stack = stack.child(
                    row()
                        .flex_none()
                        .gap(s.p(10.))
                        .px(s.p(10.))
                        .py(s.p(5.))
                        .rounded(s.p(5.))
                        .bg(s.plot_bg)
                        .child(s.section_label("RAW").text_color(s.faint))
                        .child(self.num(raw).text_size(s.p(11.5)).text_color(s.muted)),
                );
            }
            stack = stack.child(
                s.label(
                    item.event
                        .summary
                        .clone()
                        .unwrap_or_else(|| self.t("noDecodeResult")),
                )
                .px(s.p(2.))
                .py(s.p(2.)),
            );
        }
        let body = col()
            .id(("pd-detail", index))
            .items_start()
            .overflow_scroll()
            .track_scroll(&self.pd.detail_scroll)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(stack);
        pane.child(topbar).child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(body)
                .child(s.scrollbar(&self.pd.detail_scroll, cx))
                .child(s.h_scrollbar(&self.pd.detail_scroll, cx)),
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
        let layout_key = (
            self.prefs.flag("useSystemTime"),
            (self.skin.scale * 100.).round() as i32,
        );
        if self.pd.layout_key != layout_key {
            self.pd.layout_key = layout_key;
            if self.pd.scroll.item_count() > 0 {
                self.pd.scroll.remeasure();
            }
        }
        let min_table_w = self.pd_min_table_width();
        let header = div()
            .id("pd-head")
            .h(s.p(26.))
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(s.line)
            .bg(s.panel)
            .font_weight(FontWeight::MEDIUM)
            .text_color(s.muted)
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                scroll::shift_scroll_x(&this.pd.h_scroll, event, window, cx);
            }))
            .child(self.pd_columns(None));
        let mut list = s
            .dock_panel()
            .relative()
            .flex_none()
            .min_h_0()
            .min_w_0()
            .when(side, |b| b.h_full().w(relative(self.pd.split)))
            .when(!side, |b| b.w_full().h(relative(self.pd.split)));
        list = if self.pd.visible.rows.is_empty() {
            list.child(
                div()
                    .id("pd-hscroll-empty")
                    .flex()
                    .flex_col()
                    .items_start()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.pd.h_scroll)
                    .child(div().w_full().min_w(s.p(min_table_w)).child(header)),
            )
            .child(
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
            let view = cx.entity().clone();
            let messages = gpui::list(self.pd.scroll.clone(), move |i, _, cx| {
                view.update(cx, |this, cx| this.pd_row(i, cx).into_any_element())
            })
            .w_full()
            .flex_1()
            .min_h_0();
            list.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        div()
                            .id("pd-hscroll")
                            .flex()
                            .flex_col()
                            .items_start()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_x_scroll()
                            .restrict_scroll_to_axis()
                            .track_scroll(&self.pd.h_scroll)
                            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                                scroll::shift_scroll_x(&this.pd.h_scroll, event, window, cx);
                            }))
                            .child(
                                col()
                                    .w_full()
                                    .min_w(s.p(min_table_w))
                                    .flex_1()
                                    .min_h_0()
                                    .child(header)
                                    .child(messages),
                            ),
                    )
                    .child(s.list_scrollbar(&self.pd.scroll, cx))
                    .child(s.h_scrollbar(&self.pd.h_scroll, cx)),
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
