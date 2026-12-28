// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
mod view;

use super::*;
use crate::pd_capture::{self, PdEvent, PdImportEvent, PdLog, PAGE};
use crate::recording::csv::system_time;
use serde::ser::{SerializeMap, Serializer};
use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{self, BufReader, Write};
use std::num::NonZeroUsize;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

const PD_SOFT_CAP: usize = 500_000;

#[derive(Default, Clone)]
pub(super) struct Messages {
    pages: Vec<Arc<Vec<PdImportEvent>>>,
    len: usize,
    count: usize,
    last_seq: Option<u64>,
    origin: Option<u64>,
    dividers: VecDeque<(u64, u64)>,
    imported: bool,
}

impl Messages {
    fn push(&mut self, item: PdImportEvent) {
        if !item.event.divider {
            self.origin.get_or_insert(item.event.t);
            self.count += 1;
            if let Some(seq) = item.event.seq {
                self.last_seq = Some(seq);
            }
        }
        if self.len.is_multiple_of(PAGE) {
            self.pages.push(Arc::new(Vec::with_capacity(PAGE)));
        }
        Arc::make_mut(self.pages.last_mut().unwrap()).push(item);
        self.len += 1;
    }

    fn get(&self, index: usize) -> &PdImportEvent {
        &self.pages[index / PAGE][index % PAGE]
    }

    fn divider(&mut self, generation: u64, time: u64) {
        if self.len == 0 || self.get(self.len - 1).event.divider {
            return;
        }
        self.push(PdImportEvent {
            event: Arc::new(PdEvent::divider(time, generation)),
            meta: None,
        });
    }

    fn append_page(&mut self, generation: u64, events: Vec<Arc<PdEvent>>) -> Result<(), String> {
        for event in events {
            let expected = self.last_seq.map_or(0, |n| n + 1);
            if event.gen != generation || event.seq != Some(expected) {
                return Err(format!(
                    "PD generation {generation}, expected seq {expected}"
                ));
            }
            if self.imported {
                self.divider(generation, event.t);
                self.imported = false;
            }
            self.push(PdImportEvent { event, meta: None });
            while self
                .dividers
                .front()
                .is_some_and(|(end, _)| *end <= expected)
            {
                let (_, time) = self.dividers.pop_front().unwrap();
                self.divider(generation, time);
            }
        }
        Ok(())
    }

    // An export includes the last captured message even if the virtual list
    // is paused, filtered, or still paging through a previous burst.
    pub fn complete(
        &mut self,
        source: &std::sync::Mutex<PdLog>,
        generation: u64,
        through: Option<u64>,
    ) -> io::Result<()> {
        while self.last_seq < through {
            let page = source
                .lock()
                .map_err(|_| io::Error::other("PD log lock poisoned"))?
                .page_after(generation, self.last_seq, through)
                .map_err(io::Error::other)?;
            if page.events.is_empty() || page.through_seq != through {
                return Err(io::Error::other("incomplete PD snapshot"));
            }
            self.append_page(generation, page.events)
                .map_err(io::Error::other)?;
        }
        Ok(())
    }

    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let date = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        write!(
            out,
            r#"{{"app":"laPower","kind":"pd-capture","version":2,"exportedAt":"{date}","entries":["#
        )?;
        for i in 0..self.len {
            if i > 0 {
                out.write_all(b",")?;
            }
            let item = self.get(i);
            // Write the capture schema directly. Session cursors stay in memory
            // and a bus sample uses its original f32 precision on disk.
            let event = &item.event;
            let mut writer = serde_json::Serializer::new(&mut *out);
            let mut entry = writer.serialize_map(None)?;
            entry.serialize_entry("t", &event.t)?;
            let clock = system_time(event.t as f64);
            if !clock.is_empty() {
                entry.serialize_entry("systemTime", &clock)?;
            }
            if event.divider {
                entry.serialize_entry("divider", &true)?;
            } else {
                for (key, field) in [
                    ("sop", &event.sop),
                    ("type", &event.msg_type),
                    ("role", &event.role),
                    ("summary", &event.summary),
                    ("id", &event.id),
                    ("obj", &event.obj),
                    ("rev", &event.rev),
                    ("direction", &event.direction),
                ] {
                    if let Some(value) = field {
                        entry.serialize_entry(key, value)?;
                    }
                }
                for (key, value) in [("vbus", event.vbus), ("ibus", event.ibus)] {
                    if let Some(reading) = value.filter(|n| n.is_finite()) {
                        entry.serialize_entry(key, &reading)?;
                    }
                }
                if let Some(bytes) = event.bytes.as_ref().filter(|data| !data.is_empty()) {
                    entry.serialize_entry("bytes", bytes)?;
                } else if let Some(meta) = &item.meta {
                    entry.serialize_entry("meta", meta)?;
                }
            }
            entry.end()?;
        }
        out.write_all(b"]}\n")
    }
}

#[derive(Clone, Copy)]
struct VisibleRow {
    index: usize,
    number: Option<NonZeroUsize>,
}

#[derive(Default)]
struct Projection {
    rows: Vec<VisibleRow>,
    count: usize,
    pending_divider: Option<usize>,
}

impl Projection {
    fn clear(&mut self) {
        self.rows.clear();
        self.count = 0;
        self.pending_divider = None;
    }

    fn extend(&mut self, log: &Messages, range: Range<usize>, filter: &str, hide_crc: bool) {
        for i in range {
            let event = &log.get(i).event;
            if event.divider {
                if self.count == 0 {
                    continue;
                }
                if filter.is_empty() {
                    if self.rows.last().is_some_and(|row| row.number.is_some()) {
                        self.rows.push(VisibleRow {
                            index: i,
                            number: None,
                        });
                    }
                } else {
                    self.pending_divider = Some(i);
                }
                continue;
            }
            if matches(event, filter, hide_crc) {
                if let Some(divider) = self.pending_divider.take() {
                    self.rows.push(VisibleRow {
                        index: divider,
                        number: None,
                    });
                }
                self.count += 1;
                self.rows.push(VisibleRow {
                    index: i,
                    number: NonZeroUsize::new(self.count),
                });
            }
        }
    }
}

pub(super) struct Analysis {
    pub generation: u64,
    pub log: Messages,
    pub resize_start: Option<(Point<Pixels>, f32)>,
    body: Rc<Cell<Bounds<Pixels>>>,
    horizon: Option<u64>,
    fetching: bool,
    pub loading: bool,
    filter: String,
    hide_crc: bool,
    autoscroll: bool,
    // Store both the row boundary and the count. Dividers do not count as buffered messages.
    frozen: Option<(usize, usize)>,
    projected: usize,
    visible: Projection,
    layout_key: (bool, i32),
    revision: u64,
    selected: Option<usize>,
    detail: Option<Value>,
    split: f32,
    scroll: ListState,
    h_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
}

impl Default for Analysis {
    fn default() -> Self {
        Self {
            generation: 0,
            log: Messages::default(),
            resize_start: None,
            body: Default::default(),
            horizon: None,
            fetching: false,
            loading: false,
            filter: String::new(),
            hide_crc: true,
            autoscroll: true,
            frozen: None,
            projected: 0,
            visible: Projection::default(),
            layout_key: (false, 100),
            revision: 0,
            selected: None,
            detail: None,
            split: 0.55,
            scroll: ListState::new(0, ListAlignment::Top, px(200.)),
            h_scroll: Default::default(),
            detail_scroll: Default::default(),
        }
    }
}

fn display_type(kind: &str) -> String {
    match kind {
        "Source_Capabilities" => "Source Cap",
        "Sink_Capabilities" => "Sink Cap",
        "Source_Capabilities_Extended" => "Src Cap Ext",
        "Sink_Capabilities_Extended" => "Snk Cap Ext",
        "EPR_Source_Capabilities" => "EPR Src Cap",
        "EPR_Sink_Capabilities" => "EPR Snk Cap",
        "Get_Source_Cap" => "Get Src Cap",
        "Get_Sink_Cap" => "Get Snk Cap",
        "Get_Source_Cap_Extended" => "Get Src Cap Ext",
        "Get_Sink_Cap_Extended" => "Get Snk Cap Ext",
        "Vendor_Defined_Extended" => "VDM Ext",
        "Data_Reset_Complete" => "Data Reset Done",
        "Get_Source_Info" => "Get Src Info",
        _ => return kind.replace('_', " "),
    }
    .into()
}

fn matches(event: &PdEvent, filter: &str, hide_crc: bool) -> bool {
    if event.divider {
        return false;
    }
    let kind = event.msg_type.as_deref().unwrap_or("");
    if hide_crc && kind.eq_ignore_ascii_case("GoodCRC") {
        return false;
    }
    let contains = |s: &str| s.to_lowercase().contains(filter);
    filter.is_empty()
        || contains(kind)
        || contains(&display_type(kind))
        || event.direction.as_deref().is_some_and(contains)
        || event.summary.as_deref().is_some_and(contains)
}

impl Analysis {
    pub fn count(&self) -> usize {
        self.log.count
    }

    // Legacy entries without bytes are visible but occupy no backend sequence.
    fn full(&self) -> bool {
        self.log.last_seq == Some(pd_capture::PD_LOG_HARD_CAP as u64 - 1)
    }

    pub fn resume(&mut self) {
        self.frozen = None;
        self.update_projection();
    }

    fn update_projection(&mut self) {
        let len = self.frozen.map_or(self.log.len, |(row, _)| row);
        let prev = self.visible.rows.len();
        let range = self.projected..len;
        let visible = &mut self.visible;
        visible.extend(&self.log, range, &self.filter, self.hide_crc);
        self.projected = len;
        let next = self.visible.rows.len();
        if next != prev {
            if prev == 0 {
                self.scroll.reset_with_uniform_height(next, px(26.));
            } else {
                self.scroll.splice(prev..prev, next - prev);
            }
            if self.autoscroll {
                self.scroll.scroll_to_end();
            }
        }
    }

    fn replace(&mut self, generation: u64, mut log: Messages) -> Messages {
        self.generation = generation;
        self.selected = None;
        self.detail = None;
        self.projected = 0;
        self.visible.clear();
        self.scroll.reset(0);
        self.h_scroll.set_offset(Point::default());
        self.frozen = self.frozen.map(|_| (log.len, log.count));
        self.horizon = log.last_seq;
        self.fetching = false;
        self.revision += 1;
        log.imported = log.len > 0;
        std::mem::replace(&mut self.log, log)
    }
}

impl Desktop {
    pub(super) fn catch_up(
        &mut self,
        generation: u64,
        through: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.pd.generation || self.pd.loading {
            return;
        }
        let Some(end) = through.or_else(|| self.backend.pd_log.lock().ok()?.last_seq(generation))
        else {
            return;
        };
        self.pd.horizon = self.pd.horizon.max(Some(end));
        if self.pd.fetching || self.pd.log.last_seq >= self.pd.horizon {
            return;
        }
        self.pd.fetching = true;
        let source = self.backend.pd_log.clone();
        let after = self.pd.log.last_seq;
        let horizon = self.pd.horizon;
        self.work(
            cx,
            move || {
                source
                    .lock()
                    .map_err(|_| "PD log lock poisoned".to_owned())?
                    .page_after(generation, after, horizon)
            },
            move |this, page, cx| {
                if generation != this.pd.generation {
                    return;
                }
                this.pd.fetching = false;
                if this.pd.loading {
                    return;
                }
                let page = match page {
                    Ok(page) if page.generation == generation => page,
                    Ok(_) => return,
                    Err(detail) => {
                        this.alert(
                            this.t("pdListUpdateFailed").replace("{detail}", &detail),
                            cx,
                        );
                        return;
                    }
                };
                if page.events.is_empty() {
                    return;
                }
                let before = this.pd.count();
                if let Err(detail) = this.pd.log.append_page(generation, page.events) {
                    this.alert(
                        this.t("pdListUpdateFailed").replace("{detail}", &detail),
                        cx,
                    );
                    return;
                }
                this.pd.update_projection();
                if this.pd.full() {
                    this.sync_pd_capture();
                    this.alert(this.t("pdCaptureFull"), cx);
                } else if before < PD_SOFT_CAP && this.pd.count() >= PD_SOFT_CAP {
                    this.alert(
                        this.t("pdSoftCap")
                            .replace("{count}", &PD_SOFT_CAP.to_string()),
                        cx,
                    );
                }
                let through = this.pd.horizon.max(page.through_seq);
                if this.pd.log.last_seq < through {
                    this.catch_up(generation, through, cx);
                }
            },
        );
    }

    pub(super) fn pd_divider(&mut self, generation: u64, time: u64, cx: &mut Context<Self>) {
        if generation != self.pd.generation || self.pd.loading {
            return;
        }
        let horizon = self
            .backend
            .pd_log
            .lock()
            .ok()
            .and_then(|log| log.last_seq(generation));
        if let Some(end) = horizon.filter(|end| Some(*end) > self.pd.log.last_seq) {
            self.pd.log.dividers.push_back((end, time));
            self.catch_up(generation, Some(end), cx);
        } else {
            self.pd.log.divider(generation, time);
            self.pd.update_projection();
            cx.notify();
        }
    }

    pub(super) fn filter_pd(&mut self, text: String, cx: &mut Context<Self>) {
        self.pd.filter = text.trim().to_lowercase();
        self.pd.revision += 1;
        let end = self.pd.frozen.map_or(self.pd.log.len, |(row, _)| row);
        if end < 8192 {
            self.pd.visible.clear();
            self.pd.scroll.reset(0);
            self.pd.projected = 0;
            self.pd.update_projection();
            cx.notify();
            return;
        }
        let revision = self.pd.revision;
        let filter = self.pd.filter.clone();
        let hide_crc = self.pd.hide_crc;
        let snapshot = self.pd.log.clone();
        self.work(
            cx,
            move || {
                let mut visible = Projection::default();
                visible.extend(&snapshot, 0..end, &filter, hide_crc);
                visible
            },
            move |this, visible, cx| {
                if revision != this.pd.revision {
                    return;
                }
                let count = visible.rows.len();
                this.pd.visible = visible;
                this.pd.scroll.reset_with_uniform_height(count, px(26.));
                this.pd.projected = end;
                this.pd.update_projection();
                if this.pd.autoscroll && !this.pd.visible.rows.is_empty() {
                    this.pd.scroll.scroll_to_end();
                }
                cx.notify();
            },
        );
    }

    pub(super) fn clear_pd(&mut self, cx: &mut Context<Self>) {
        if self.pd.loading {
            return;
        }
        let (generation, old_log) = self.backend.pd_log.lock().unwrap().take_cleared();
        let old = self.pd.replace(generation, Messages::default());
        self.sync_pd_capture();
        cx.background_spawn(async move {
            drop((old, old_log));
        })
        .detach();
        cx.notify();
    }

    pub(super) fn import_pd(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.pd.loading = true;
        self.backend
            .pd_capture_enabled
            .store(false, Ordering::Release);
        let previous = self.pd.generation;
        self.work(
            cx,
            move || -> Result<_, crate::app_error::AppError> {
                let failure = |e: String| crate::app_error::AppError::new("csvImportFailed", e);
                let file = std::fs::File::open(path).map_err(|e| failure(e.to_string()))?;
                let (log, events) = pd_capture::import_from_reader(
                    BufReader::with_capacity(1024 * 1024, file),
                    previous,
                )?;
                let generation = log.generation();
                let mut entries = Messages::default();
                for mut entry in events {
                    if entry.event.msg_type.is_none() && entry.meta.is_some() {
                        legacy_summary(&mut entry);
                    }
                    entries.push(entry);
                }
                Ok((generation, log, entries))
            },
            |this, result, cx| {
                this.files.importing = false;
                this.pd.loading = false;
                match result {
                    Ok((generation, log, entries)) => {
                        let old_log =
                            std::mem::replace(&mut *this.backend.pd_log.lock().unwrap(), log);
                        let old = this.pd.replace(generation, entries);
                        cx.background_spawn(async move {
                            drop((old, old_log));
                        })
                        .detach();
                        this.filter_pd(this.pd.filter.clone(), cx);
                        this.alert(
                            this.t("importPdCount")
                                .replace("{count}", &this.pd.count().to_string()),
                            cx,
                        );
                    }
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
                this.sync_pd_capture();
                this.catch_up(this.pd.generation, None, cx);
                this.run_pending(cx);
            },
        );
    }

    pub(super) fn pd_capture_enabled(&self, recording: bool) -> bool {
        !self.pd.loading && !self.pd.full() && (!self.prefs.flag("pdFollowRecording") || recording)
    }

    pub(super) fn sync_pd_capture(&self) {
        self.backend
            .pd_capture_enabled
            .store(self.pd_capture_enabled(self.recording), Ordering::Release);
    }

    pub(super) fn select_pd(&mut self, index: usize, cx: &mut Context<Self>) {
        let item = self.pd.log.get(index);
        if item.event.divider {
            return;
        }
        if self.pd.selected != Some(index) {
            self.pd.detail_scroll.set_offset(Point::default());
        }
        self.pd.selected = Some(index);
        self.pd.detail = item.meta.clone().or_else(|| {
            let seq = item.event.seq?;
            let meta = self
                .backend
                .pd_log
                .lock()
                .ok()?
                .meta_in_generation(seq, self.pd.generation)?
                .clone();
            serde_json::to_value(meta).ok()
        });
        cx.notify();
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value["value"]
        .as_array()?
        .iter()
        .find(|child| child["field"] == key)
}

fn legacy_summary(item: &mut PdImportEvent) {
    let Some(meta) = item.meta.as_ref() else {
        return;
    };
    let header = field(meta, "Message Header").or_else(|| field(meta, "Extended Message Header"));
    let read = |node: &Value, key: &str| field(node, key).map(|v| view::leaf(&v["value"]));
    let event = Arc::make_mut(&mut item.event);
    event.sop = read(meta, "SOP*")
        .or_else(|| read(meta, "SOP"))
        .or_else(|| Some("?".into()));
    event.msg_type = header
        .and_then(|h| read(h, "Message Type"))
        .or_else(|| Some("?".into()));
    if let Some(header) = header {
        event.id = read(header, "MessageID");
        event.obj = read(header, "Number of Data Objects");
        event.rev = read(header, "Specification Revision").map(|v| pd_capture::spec_rev_short(&v));
        let plug = read(header, "Cable Plug");
        let role = match read(header, "Port Power Role").as_deref() {
            Some("Source") => "SRC",
            Some("Sink") => "SNK",
            _ if plug.is_some() => "CBL",
            _ => "",
        };
        event.role = Some(role.into());
        event.direction = Some(pd_capture::direction(
            event.sop.as_deref().unwrap_or_default(),
            role,
            plug.as_deref(),
        ));
    }
    if let Some(objects) = field(meta, "Data Objects")
        .or_else(|| field(meta, "Data Block"))
        .and_then(|v| v["value"].as_array())
    {
        let quicks = objects
            .iter()
            .filter_map(|v| v["quick_pdo"].as_str().or_else(|| v["quick_rdo"].as_str()))
            .map(str::to_string)
            .collect::<Vec<_>>();
        event.summary = Some(pd_capture::format_quicks(
            event.msg_type.as_deref().unwrap_or_default(),
            &quicks,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{pd_capture, Messages, PdEvent, PdImportEvent, Projection, PAGE};
    use serde_json::json;
    use std::num::NonZeroUsize;
    use std::sync::{Arc, Mutex};

    #[test]
    fn export_finishes_a_fixed_horizon_without_leaking_future_or_retired_messages() {
        let mut report = vec![0_u8; witrn_hid::REPORT_LEN];
        report[..5].copy_from_slice(&[0xfe, 3, 224, 0x81, 0x03]);
        let entries = (0..PAGE + 4)
            .map(|i| {
                json!({
                    "t": i, "sop": "SOP", "type": "GoodCRC", "bytes": report
                })
            })
            .collect::<Vec<_>>();
        let file = json!({"app":"laPower", "kind":"pd-capture", "version":2, "entries":entries})
            .to_string();
        let (log, events) = pd_capture::import_from_reader(file.as_bytes(), 7).unwrap();
        let generation = log.generation();
        let source = Mutex::new(log);
        let mut view = Messages::default();
        view.push(events[0].clone());
        view.dividers.push_back((3, 44));
        let mut export = view.clone();
        let end = PAGE as u64 + 1;
        export.complete(&source, generation, Some(end)).unwrap();
        assert_eq!(view.count, 1);
        assert_eq!(export.count, PAGE + 2);
        assert_eq!(export.len, PAGE + 3);
        assert_eq!(export.last_seq, Some(end));
        assert!(export.get(4).event.divider);
        assert_eq!(export.get(5).event.seq, Some(4));
        let mut bytes = Vec::new();
        export.write(&mut bytes).unwrap();
        let (loaded, rows) = pd_capture::import_from_reader(&bytes[..], generation).unwrap();
        assert_eq!(rows.len(), export.len);
        assert_eq!(loaded.last_seq(generation + 1), Some(end));
        assert_eq!(rows.last().unwrap().event.t, end);
        assert!(rows[4].event.divider);
        assert_eq!(rows[5].event.seq, Some(4));
        source.lock().unwrap().take_cleared();
        assert!(view.complete(&source, generation, Some(end)).is_err());
        assert_eq!(view.count, 1);
    }

    #[test]
    fn imported_meta_only_rows_and_dividers_have_no_live_sequence() {
        let file = json!({
            "app":"laPower", "kind":"pd-capture", "version":1,
            "entries":[
                {"t":11, "meta":{"raw":"0","field":"PD","bit_loc":null,"value":[]}},
                {"t":12, "divider":true}
            ]
        })
        .to_string();
        let (source, rows) = pd_capture::import_from_reader(file.as_bytes(), 0).unwrap();
        let generation = source.generation();
        let mut messages = Messages::default();
        for row in rows {
            messages.push(row);
        }
        assert_eq!(source.last_seq(generation), None);
        assert_eq!(messages.last_seq, None);
        assert_eq!(messages.count, 1);
        let mut bytes = Vec::new();
        messages.write(&mut bytes).unwrap();
        let (_, saved) = pd_capture::import_from_reader(&bytes[..], generation).unwrap();
        assert_eq!(saved[0].meta, messages.get(0).meta);
        assert!(saved[1].event.divider);
    }

    #[test]
    fn projection_excludes_orphan_dividers_and_keeps_message_numbers_contiguous() {
        let mut messages = Messages::default();
        let make = |t: u64, seq: u64, msg_type: &str| PdImportEvent {
            event: Arc::new(PdEvent {
                t,
                gen: 1,
                seq: Some(seq),
                sop: Some("SOP".into()),
                msg_type: Some(msg_type.into()),
                ..Default::default()
            }),
            meta: None,
        };
        messages.push(make(1, 0, "GoodCRC"));
        messages.divider(1, 2);
        messages.push(make(3, 1, "Source_Capabilities"));
        messages.push(make(4, 2, "Request"));
        messages.divider(1, 5);
        messages.push(make(6, 3, "GoodCRC"));
        messages.divider(1, 7);
        messages.push(make(8, 4, "Accept"));
        messages.divider(1, 9);

        let mut visible = Projection::default();
        visible.extend(&messages, 0..messages.len, "", true);
        let numbers: Vec<Option<usize>> = visible
            .rows
            .iter()
            .map(|r| r.number.map(NonZeroUsize::get))
            .collect();
        assert_eq!(numbers, vec![Some(1), Some(2), None, Some(3), None]);

        visible.clear();
        visible.extend(&messages, 0..messages.len, "zzzzz", true);
        assert!(visible.rows.is_empty());

        visible.clear();
        visible.extend(&messages, 0..messages.len, "source", true);
        assert_eq!(visible.rows.len(), 1);
        assert_eq!(visible.rows[0].number.map(NonZeroUsize::get), Some(1));

        visible.clear();
        visible.extend(&messages, 0..messages.len, "", false);
        let all_numbers: Vec<usize> = visible
            .rows
            .iter()
            .filter_map(|r| r.number.map(NonZeroUsize::get))
            .collect();
        assert_eq!(all_numbers, vec![1, 2, 3, 4, 5]);
    }
}
