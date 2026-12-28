// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
pub(super) mod detection;
mod history;
#[cfg(feature = "showcase")]
#[path = "../../../tools/showcase/protocol.rs"]
mod showcase_history;
mod view;

use super::*;
use crate::events::TriggerUpdate;
use crate::km003c_session::trigger_worker;
use km003c::types::{DetectionState, ProtocolDetection, TriggerContext};
use km003c::{DetectionReport, PdmConfig, TriggerCommand as Command, TriggerPdo};
use std::collections::{HashSet, VecDeque};
use std::time::Instant;

const PROTOCOLS: [(&str, &str); 11] = [
    ("pd", "PD"),
    ("qc", "QC 2.0"),
    ("qc3", "QC 3.0"),
    ("fcp", "FCP"),
    ("afc", "AFC"),
    ("sfcp", "SFCP"),
    ("scp", "SCP"),
    ("vfcp", "VFCP"),
    ("ufcs", "UFCS"),
    ("bc", "BC 1.2"),
    ("apple", "Apple"),
];
const STATUSES: [&str; 6] = [
    "triggerHistoryStatusFilter",
    "triggerHistorySuccess",
    "triggerHistoryPartial",
    "triggerHistoryFailure",
    "triggerHistoryCancelled",
    "triggerHistoryRunning",
];
const HISTORY_LIMIT: usize = 64000;

struct Entry {
    started: Instant,
    time: String,
    command: Command,
    title: String,
    kind: String,
    progress: String,
    reply: String,
    elapsed: u128,
    status: &'static str,
    truncated: bool,
}

impl Entry {
    fn new(command: &Command) -> Self {
        let value = serde_json::to_value(command).unwrap();
        let kind = value["type"].as_str().unwrap().to_owned();
        let mut title = kind.clone();
        for (key, parameter) in value.as_object().unwrap() {
            if key != "type" {
                title.push_str(&format!(" {key}={parameter}"));
            }
        }
        Self {
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            started: Instant::now(),
            command: command.clone(),
            title,
            kind,
            progress: String::new(),
            reply: String::new(),
            elapsed: 0,
            status: "triggerHistoryRunning",
            truncated: false,
        }
    }

    fn size(&self) -> usize {
        self.title.len()
            + self.progress.len()
            + self.reply.len()
            + self.time.len()
            + self.status.len()
            + 32
    }

    fn trim(&mut self) {
        while self.size() > HISTORY_LIMIT {
            let text = if !self.progress.is_empty() {
                &mut self.progress
            } else {
                &mut self.reply
            };
            if text.is_empty() {
                break;
            }
            let len = text.find('\n').map_or(text.len(), |n| n + 1);
            text.drain(..len);
            self.truncated = true;
        }
    }
}

#[derive(Default)]
pub(super) struct Protocol {
    pub(super) detection: bool,
    pub report: Option<DetectionReport>,
    pub scan_meta: String,
    evidence: HashSet<String>,
    scanning: bool,
    diagnostics_open: bool,
    controls_scroll: ScrollHandle,
    history_scroll: ScrollHandle,
    advanced: bool,
    pub(super) pdm: bool,
    pub(super) context: TriggerContext,
    pub(super) pdos: Vec<TriggerPdo>,
    selected: usize,
    position: u8,
    voltage: u32,
    current: u32,
    fixed: usize,
    command_filter: String,
    status: usize,
    last_history_filter: (String, usize, String),
    history: VecDeque<Entry>,
    next_id: u64,
    running: Option<String>,
    cancelled: bool,
    timed_out: bool,
}

impl Protocol {
    pub fn new() -> Self {
        Self {
            position: 1,
            voltage: 5000,
            current: 3000,
            ..Default::default()
        }
    }

    pub fn disconnected(&mut self) {
        self.pdm = false;
        self.context = Default::default();
        self.pdos.clear();
        self.report = None;
        self.evidence.clear();
        self.scanning = false;
        self.diagnostics_open = false;
        if self.running.take().is_some() {
            if let Some(entry) = self.history.front_mut() {
                entry.status = "triggerHistoryFailure";
                entry.elapsed = entry.started.elapsed().as_millis();
            }
        }
    }

    fn merge_context(&mut self, incoming: &TriggerContext) {
        if incoming.firmware_version.is_some() {
            self.context.firmware_version = incoming.firmware_version.clone();
        }
        if incoming.firmware_diagnostic.is_some() {
            self.context.firmware_diagnostic = incoming.firmware_diagnostic.clone();
        }
        if incoming.pdm_version.is_some() {
            self.context.pdm_version = incoming.pdm_version.clone();
        }
        if incoming.applied_pdm.is_some() {
            self.context.applied_pdm = incoming.applied_pdm.clone();
        }
    }

    fn trim(&mut self) {
        if let Some(entry) = self.history.front_mut() {
            entry.trim();
        }
        let mut size: usize = self.history.iter().map(Entry::size).sum();
        while size > HISTORY_LIMIT && self.history.len() > 1 {
            size -= self.history.pop_back().unwrap().size();
        }
        if !self.command_filter.is_empty() {
            let filter = self.command_filter.as_str();
            if !self.history.iter().any(|e| e.kind == filter) {
                self.command_filter.clear();
            }
        }
    }

    fn fixed_pdo(&self, position: u8) -> Option<&TriggerPdo> {
        self.pdos.iter().find(|pdo| {
            pdo.protocol == "pd"
                && pdo.position == position
                && matches!(pdo.kind.as_str(), "fixed" | "epr_fixed")
                && !pdo.programmable
        })
    }

    fn mode(&self) -> &'static str {
        PROTOCOLS[self.selected].0
    }

    fn id_for(&mut self, mode: &str) {
        self.selected = PROTOCOLS
            .iter()
            .position(|(id, _)| *id == mode)
            .unwrap_or_default();
        self.detection = false;
        self.fixed = 0;
    }
}

impl Desktop {
    fn config(&self) -> PdmConfig {
        let config = &self.prefs.values["km003cPdm"];
        let value = |key: &str, max: u64, fallback: u8| {
            config[key]
                .as_u64()
                .filter(|n| *n <= max)
                .map_or(fallback, |n| n as u8)
        };
        PdmConfig {
            pd_type: value("pdType", 3, 1),
            em: value("em", 3, 1),
            sink: value("sink", 1, 0),
        }
    }

    fn control_ready(&self, needs_pdm: bool) -> bool {
        self.connection.controls()
            && !self.connection.busy
            && self.protocol.running.is_none()
            && (!needs_pdm || self.protocol.pdm)
            && !self.closing
    }

    pub(super) fn control_disabled_reason(&self, needs_pdm: bool) -> Option<&'static str> {
        if !self.connection.connected() {
            Some("triggerAvailableBanner")
        } else if !self.connection.controls() {
            Some("triggerUnsupportedBanner")
        } else if self.connection.busy || self.protocol.running.is_some() {
            Some("triggerHistoryRunning")
        } else if needs_pdm && !self.protocol.pdm {
            Some("triggerNeedPdm")
        } else {
            None
        }
    }

    fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        let needs_pdm = !matches!(
            command,
            Command::Raw { .. } | Command::PdmOpen { .. } | Command::PdmClose
        );
        if !self.control_ready(needs_pdm) {
            return;
        }
        let Some(generation) = self.connection.generation else {
            return;
        };
        let is_scan = matches!(command, Command::List { .. });
        let timeout = match command {
            Command::List { plus: true } => 450,
            Command::List { plus: false } => 270,
            _ => 45,
        };
        let protocol = &mut self.protocol;
        let context_change = matches!(
            command,
            Command::PdmOpen { .. }
                | Command::PdmSet { .. }
                | Command::PdmClose
                | Command::Raw { .. }
        );
        if context_change || matches!(command, Command::List { .. } | Command::PdPdo) {
            protocol.pdos.clear();
        }
        if context_change {
            protocol.report = None;
            protocol.evidence.clear();
            protocol.diagnostics_open = false;
            protocol.context = Default::default();
        }
        if is_scan {
            protocol.detection = true;
            protocol.scanning = true;
            protocol.diagnostics_open = false;
        }
        protocol.next_id += 1;
        let id = format!("{generation}-{}", protocol.next_id);
        protocol.running = Some(id.clone());
        protocol.timed_out = false;
        protocol.cancelled = false;
        protocol.history.push_front(Entry::new(&command));
        protocol.history_scroll.set_offset(Point::default());
        protocol.trim();
        // Queue before returning to the event loop so Cancel cannot be lost
        // while a background job is still waiting for a worker.
        let pending =
            trigger_worker::submit_trigger(generation, id.clone(), command, &self.backend);
        let watchdog = id.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(timeout))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.protocol.running.as_ref() == Some(&watchdog) {
                    this.protocol.timed_out = true;
                    this.cancel_command(cx);
                    this.alert(this.t("triggerTimeout"), cx);
                }
            });
        })
        .detach();
        self.work(
            cx,
            move || pending.and_then(trigger_worker::PendingTrigger::wait),
            move |this, result, cx| {
                if this.connection.generation != Some(generation)
                    || this.protocol.running.as_ref() != Some(&id)
                {
                    return;
                }
                this.protocol.running = None;
                this.protocol.scanning = false;
                let protocol = &mut this.protocol;
                let entry = protocol.history.front_mut().unwrap();
                entry.elapsed = entry.started.elapsed().as_millis();
                match result {
                    Err(error) => {
                        entry.status = if protocol.cancelled && !protocol.timed_out {
                            "triggerHistoryCancelled"
                        } else {
                            "triggerHistoryFailure"
                        };
                        entry.reply = error.clone();
                        if entry.kind == "list" {
                            if let Some(report) = &mut protocol.report {
                                report.completion = Some(
                                    if protocol.timed_out {
                                        "timeout"
                                    } else if protocol.cancelled {
                                        "cancelled"
                                    } else {
                                        "failed"
                                    }
                                    .into(),
                                );
                                report.active = None;
                            }
                        }
                        this.alert(error, cx);
                    }
                    Ok(reply) => {
                        let stale = reply.pdm_stale();
                        let outcome = reply.outcome;
                        let completion = outcome
                            .detection
                            .as_ref()
                            .and_then(|r| r.completion.as_deref());
                        entry.status = if protocol.timed_out {
                            "triggerHistoryFailure"
                        } else if completion == Some("cancelled")
                            || outcome.code.as_deref() == Some("cancelled")
                            || (protocol.cancelled && !outcome.ok)
                        {
                            "triggerHistoryCancelled"
                        } else if completion == Some("partial") {
                            "triggerHistoryPartial"
                        } else if outcome.ok {
                            "triggerHistorySuccess"
                        } else {
                            "triggerHistoryFailure"
                        };
                        if !reply.transcript.is_empty() {
                            entry.progress = reply.transcript;
                        }
                        entry.truncated |= reply.transcript_truncated;
                        entry.reply = outcome.message;
                        if outcome.ok
                            && matches!(
                                entry.kind.as_str(),
                                "pd_req"
                                    | "qc"
                                    | "qc3"
                                    | "qc3_adjust"
                                    | "fcp"
                                    | "afc"
                                    | "sfcp"
                                    | "scp"
                                    | "vfcp"
                                    | "ufcs"
                            )
                        {
                            if !entry.reply.is_empty() {
                                entry.reply.push('\n');
                            }
                            entry.reply.push_str(&this.prefs.t("triggerAcknowledged"));
                        }
                        if let Some(verification) = outcome.reset_verification {
                            let key = if verification.status == "verified" {
                                "triggerResetVerified"
                            } else {
                                "triggerResetUnconfirmed"
                            };
                            let detail = verification.detail.trim();
                            let summary = if detail.is_empty() {
                                this.prefs.t(key)
                            } else {
                                format!("{}  {detail}", this.prefs.t(key))
                            };
                            if entry.reply.trim().is_empty() || entry.reply.trim() == detail {
                                entry.reply = summary;
                            } else {
                                entry.reply.push('\n');
                                entry.reply.push_str(&summary);
                            }
                        }
                        let reset_alert = (outcome.code.as_deref() == Some("reset_unconfirmed")
                            && outcome.detection.is_none())
                        .then(|| entry.reply.clone());
                        if stale {
                            protocol.pdm = false;
                            protocol.context = Default::default();
                            protocol.pdos.clear();
                            protocol.report = None;
                            protocol.evidence.clear();
                            protocol.diagnostics_open = false;
                        } else {
                            let mut report_pdos = Vec::new();
                            if let Some(report) = outcome.detection {
                                report_pdos = report.pdos.clone();
                                protocol.report = Some(report);
                            } else if entry.kind == "list" {
                                if let Some(report) = &mut protocol.report {
                                    let state = if protocol.timed_out {
                                        "timeout"
                                    } else if protocol.cancelled {
                                        "cancelled"
                                    } else if outcome.ok {
                                        "partial"
                                    } else {
                                        "failed"
                                    };
                                    report.completion = Some(state.into());
                                    report.active = None;
                                    report_pdos = report.pdos.clone();
                                }
                            }
                            if !outcome.pdos.is_empty()
                                && (entry.kind != "pd_req" || protocol.pdos.is_empty())
                            {
                                protocol.pdos = outcome.pdos;
                            } else if !report_pdos.is_empty() && protocol.pdos.is_empty() {
                                protocol.pdos = report_pdos;
                            }
                            protocol.pdm = outcome.pdm_open;
                            protocol.context = outcome.context;
                            if !protocol.pdm || entry.kind == "raw" {
                                protocol.pdos.clear();
                            }
                        }
                        if let Some(message) = reset_alert {
                            this.alert(message, cx);
                        }
                    }
                }
                this.protocol.trim();
            },
        );
        cx.notify();
    }

    fn cancel_command(&mut self, cx: &mut Context<Self>) {
        if let Some(generation) = self.connection.generation {
            self.protocol.cancelled = true;
            if let Err(e) = trigger_worker::cancel_trigger(generation, &self.backend) {
                self.alert(self.prefs.error(&e), cx);
            }
            cx.notify();
        }
    }

    pub(super) fn scan_protocol(&mut self, full: bool, cx: &mut Context<Self>) {
        if !self.control_ready(true) {
            return;
        }
        self.protocol.detection = true;
        self.protocol.report = None;
        let device = self
            .connection
            .device()
            .map(|d| d.model_name.as_str())
            .unwrap_or_default();
        self.protocol.scan_meta = format!(
            "{}   ·   {}   ·   {}",
            device,
            self.t(if full { "fullScan" } else { "scan" }),
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        );
        self.protocol.evidence.clear();
        self.protocol.diagnostics_open = false;
        self.command(Command::List { plus: full }, cx);
    }

    pub(super) fn pdm_closed(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.connection.generation != Some(generation) {
            return;
        }
        self.protocol.pdm = false;
        self.protocol.context = Default::default();
        self.protocol.pdos.clear();
        self.protocol.report = None;
        self.protocol.evidence.clear();
        self.protocol.scanning = false;
        self.protocol.diagnostics_open = false;
        self.alert(self.t("triggerNeedPdm"), cx);
    }

    pub(super) fn trigger_progress(
        &mut self,
        generation: u64,
        request: &str,
        update: TriggerUpdate,
        cx: &mut Context<Self>,
    ) {
        if self.connection.generation != Some(generation)
            || self.protocol.running.as_deref() != Some(request)
        {
            return;
        }
        match update {
            TriggerUpdate::Text(text) if !text.is_empty() => {
                if let Some(entry) = self.protocol.history.front_mut() {
                    entry.progress.push_str(&text);
                    entry.progress.push('\n');
                }
                self.protocol.trim();
            }
            TriggerUpdate::Text(_) => return,
            TriggerUpdate::Detection(report) => {
                self.protocol.merge_context(&report.context);
                if !report.pdos.is_empty() {
                    self.protocol.pdos = report.pdos.clone();
                }
                self.protocol.report = Some(*report);
            }
        }
        cx.notify();
    }

    fn request_command(&self, cx: &App) -> Result<Command, String> {
        let protocol = &self.protocol;
        let mode = protocol.mode();
        let voltage = || {
            self.value("voltage", cx)
                .parse::<u32>()
                .ok()
                .filter(|v| *v <= 60000)
                .ok_or_else(|| self.t("voltageInvalid"))
        };
        let current = || {
            self.value("current", cx)
                .parse::<u32>()
                .ok()
                .filter(|v| *v <= 10000)
                .ok_or_else(|| self.t("currentInvalid"))
        };
        let position = || {
            self.value("position", cx)
                .parse::<u8>()
                .ok()
                .filter(|p| (1..=15).contains(p))
                .ok_or_else(|| {
                    self.t("positionInvalid").replace(
                        "{field}",
                        &self.t(if mode == "pd" {
                            "pdoPosition"
                        } else {
                            "requestPosition"
                        }),
                    )
                })
        };
        let fixed = ["5V", "9V", "12V", "20V"][protocol.fixed].to_owned();
        Ok(match mode {
            "pd" => {
                let position = position()?;
                let volt_mv = if protocol.fixed_pdo(position).is_some() {
                    None
                } else {
                    Some(voltage()?)
                };
                Command::PdReq {
                    position,
                    volt_mv,
                    cur_ma: Some(current()?),
                }
            }
            "ufcs" => Command::Ufcs {
                req: position()?,
                volt_mv: Some(voltage()?),
                cur_ma: Some(current()?),
            },
            "qc" => Command::Qc { voltage: fixed },
            "fcp" => Command::Fcp { voltage: fixed },
            "afc" => Command::Afc { voltage: fixed },
            "sfcp" => Command::Sfcp { voltage: fixed },
            "qc3" => Command::Qc3 {
                volt_mv: voltage()?,
            },
            "scp" => Command::Scp {
                volt_mv: voltage()?,
                cur_ma: current()?,
            },
            "vfcp" => Command::Vfcp {
                volt_mv: voltage()?,
                cur_ma: current()?,
            },
            _ => Command::Entry {
                protocol: mode.into(),
            },
        })
    }

    fn populate(&mut self, mode: &str, position: u8, voltage: u32, current: u32) {
        self.protocol.id_for(mode);
        self.protocol.controls_scroll.set_offset(Point::default());
        self.protocol.position = position;
        self.protocol.voltage = voltage;
        self.protocol.current = current;
        for key in ["position", "voltage", "current"] {
            self.fields.remove(key);
        }
    }

    fn fill_pdo(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(pdo) = self.protocol.pdos.get(index).cloned() else {
            return;
        };
        let voltage = if pdo.programmable {
            self.value("voltage", cx)
                .parse::<u32>()
                .unwrap_or_default()
                .max(pdo.volt_min_mv)
                .min(pdo.volt_max_mv)
        } else {
            pdo.volt_max_mv
        };
        let current = pdo
            .cur_ma
            .unwrap_or_else(|| self.value("current", cx).parse().unwrap_or(3000));
        self.populate(&pdo.protocol, pdo.position, voltage, current);
        cx.notify();
    }
}
