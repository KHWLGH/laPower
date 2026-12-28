// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Background CDC trigger worker thread for POWER-Z meters.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use crate::events::{Feed, Notice, TriggerUpdate};
use km003c::trigger::{PdoCache, TriggerSession};
use km003c::{TriggerCommand, TriggerOutcome};

use crate::AppState;

/// How often the trigger thread checks whether its session is still running.
const TRIGGER_IDLE: Duration = Duration::from_millis(100);

pub(super) const MAX_TRANSCRIPT_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub(super) struct TriggerTranscript {
    pub(super) lines: VecDeque<String>,
    pub(super) bytes: usize,
    pub(super) truncated: bool,
}

impl TriggerTranscript {
    pub(super) fn push(&mut self, text: &str) {
        for line in text.lines().filter(|line| !line.is_empty()) {
            // A single oversized line is discarded whole, never inside UTF-8.
            if line.len() + 1 > MAX_TRANSCRIPT_BYTES {
                self.lines.clear();
                self.bytes = 0;
                self.truncated = true;
                continue;
            }
            while self.bytes + line.len() + 1 > MAX_TRANSCRIPT_BYTES {
                if let Some(old) = self.lines.pop_front() {
                    self.bytes -= old.len() + 1;
                    self.truncated = true;
                }
            }
            self.bytes += line.len() + 1;
            self.lines.push_back(line.to_string());
        }
    }
}

pub(crate) struct TriggerReply {
    pub(crate) outcome: TriggerOutcome,
    pub(crate) transcript: String,
    pub(crate) transcript_truncated: bool,
    pub(super) pdm_epoch: u64,
    pub(super) current_pdm_epoch: Arc<AtomicU64>,
}

impl TriggerReply {
    pub(crate) fn pdm_stale(&self) -> bool {
        self.current_pdm_epoch.load(Ordering::Acquire) != self.pdm_epoch
    }
}

/// Handles the trigger commands need, kept outside the device slot so a draining stream
/// never blocks a cancel.
pub(crate) struct Km003cControl {
    pub(crate) generation: u64,
    pub(super) tx: mpsc::Sender<TriggerMsg>,
    pub(super) busy: Arc<AtomicBool>,
    pub(super) cancel: Arc<AtomicBool>,
}

pub(super) enum TriggerMsg {
    Run {
        cmd: TriggerCommand,
        req_id: String,
        reply: mpsc::Sender<TriggerReply>,
    },
    /// The bulk handle was reopened; the CDC port and entered protocol are stale.
    DropCdc,
}

/// Commands run one at a time, in arrival order, until the session stops.
pub(super) fn trigger_loop(
    mut session: TriggerSession,
    rx: mpsc::Receiver<TriggerMsg>,
    running: Arc<AtomicBool>,
    pdo_cache: PdoCache,
    feed: Arc<Feed>,
    generation: u64,
    pdm_epoch: Arc<AtomicU64>,
) {
    while running.load(Ordering::Acquire) {
        match rx.recv_timeout(TRIGGER_IDLE) {
            Ok(TriggerMsg::Run { cmd, req_id, reply }) => {
                let mut transcript = TriggerTranscript::default();
                let notify = |update| {
                    feed.send(Notice::TriggerProgress {
                        generation,
                        request: req_id.clone(),
                        update,
                    })
                };
                let outcome = session.run_with_detection(
                    &cmd,
                    &pdo_cache,
                    &mut |text| {
                        transcript.push(text);
                        notify(TriggerUpdate::Text(text.to_owned()));
                    },
                    &mut |report| notify(TriggerUpdate::Detection(Box::new(report.clone()))),
                );
                let epoch = pdm_epoch.load(Ordering::Acquire);
                let _ = reply.send(TriggerReply {
                    outcome,
                    transcript: transcript.lines.into_iter().collect::<Vec<_>>().join("\n"),
                    transcript_truncated: transcript.truncated,
                    pdm_epoch: epoch,
                    current_pdm_epoch: Arc::clone(&pdm_epoch),
                });
            }
            Ok(TriggerMsg::DropCdc) => {
                if session.drop_cdc() {
                    pdm_epoch.fetch_add(1, Ordering::AcqRel);
                    feed.send(Notice::PdmClosed { generation });
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Own the busy flag from submission until the worker replies or its channel closes.
pub(crate) struct PendingTrigger {
    busy: Arc<AtomicBool>,
    outcome: mpsc::Receiver<TriggerReply>,
}

impl Drop for PendingTrigger {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::Release);
    }
}

impl PendingTrigger {
    pub(crate) fn wait(self) -> Result<TriggerReply, String> {
        self.outcome.recv().map_err(|_| "协议控制线程已退出".into())
    }
}

pub(crate) fn submit_trigger(
    generation: u64,
    req_id: String,
    cmd: TriggerCommand,
    state: &AppState,
) -> Result<PendingTrigger, String> {
    let (tx, busy, cancel) = {
        let slot = state.km003c.lock().map_err(|_| "KM003C 控制状态已损坏")?;
        let control = slot
            .as_ref()
            .filter(|control| control.generation == generation)
            .ok_or("设备未连接或已更换")?;
        (
            control.tx.clone(),
            Arc::clone(&control.busy),
            Arc::clone(&control.cancel),
        )
    };
    if busy.swap(true, Ordering::AcqRel) {
        return Err("上一条协议命令仍在执行".into());
    }
    // Cleared before sending: a cancel that races the dequeue still applies to this command.
    cancel.store(false, Ordering::Release);
    let (reply, outcome) = mpsc::channel();
    let pending = PendingTrigger { busy, outcome };
    tx.send(TriggerMsg::Run { cmd, req_id, reply })
        .map_err(|_| "设备未连接")?;
    Ok(pending)
}

/// Abort the command in flight; its reply arrives with code `cancelled`.
pub(crate) fn cancel_trigger(
    generation: u64,
    state: &AppState,
) -> Result<(), crate::app_error::AppError> {
    let result: Result<(), String> = (|| {
        let slot = state.km003c.lock().map_err(|_| "KM003C 控制状态已损坏")?;
        if let Some(control) = slot
            .as_ref()
            .filter(|control| control.generation == generation)
        {
            control.cancel.store(true, Ordering::Release);
        }
        Ok(())
    })();
    result.map_err(|detail| crate::app_error::AppError::new("backendFailure", detail))
}
