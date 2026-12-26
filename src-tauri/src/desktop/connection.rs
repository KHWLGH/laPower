// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::pd_capture::now_ms;
use crate::stream::End;
use crate::{stream_commands, temp_commands, DeviceFamily, DeviceInfo};

#[derive(Default)]
pub(super) struct Connection {
    pub devices: Vec<DeviceInfo>,
    pub selected: usize,
    pub generation: Option<u64>,
    pub busy: bool,
    pub scanning: bool,
    pub temp_on: bool,
    pub temp_busy: bool,
    pub pause_requested: bool,
    disconnect_requested: bool,
    disconnecting: bool,
    temp_lost: bool,
    pub skip_preferences: bool,
}

pub(super) struct Shutdown {
    end: Option<End>,
}

impl Shutdown {
    pub fn finish(self, backend: &AppState) -> Result<(), crate::app_error::AppError> {
        stream_commands::finish_shutdown(
            self.end.as_ref().map(|e| e.generation),
            self.end.map(|e| e.last_seq),
            backend,
        )
    }
}

pub(super) fn drain_capture(
    generation: Option<u64>,
    state: &AppState,
    feed: &Feed,
    prefs: &Preferences,
) -> Result<Shutdown, String> {
    let end = stream_commands::drain(generation, state).map_err(|e| prefs.error(&e))?;
    if let Some(end) = &end {
        let capture = feed.capture.lock().unwrap();
        let complete = capture.generation == end.generation
            && capture.ended
            && !capture.failed
            && capture.seq == end.last_seq;
        let consumed = capture.seq;
        drop(capture);
        if !complete {
            // Only a stopped, joined session with a real end receipt can be retired.
            // Surface the loss and leave recovery data available for inspection.
            stream_commands::abandon(end.generation, state).map_err(|e| prefs.error(&e))?;
            return Err(prefs
                .t("deviceCaptureStopped")
                .replace("{detail}", &format!("seq {consumed} / {}", end.last_seq)));
        }
    } else if generation.is_some() {
        return Err(prefs
            .t("deviceDisconnectionFailed")
            .replace("{detail}", "missing stream end receipt"));
    }
    Ok(Shutdown { end })
}

impl Connection {
    pub fn connected(&self) -> bool {
        self.generation.is_some()
    }

    pub fn device(&self) -> Option<&DeviceInfo> {
        self.devices.get(self.selected)
    }

    pub fn high_rate(&self) -> bool {
        self.device()
            .is_some_and(|d| d.family == DeviceFamily::Km003c && d.max_rate_hz >= 1000)
    }

    pub fn controls(&self) -> bool {
        self.connected() && self.device().is_some_and(|d| d.controls)
    }
}

impl Desktop {
    pub(super) fn refresh_devices(&mut self, cx: &mut Context<Self>) {
        if self.connection.scanning || self.connection.connected() || self.connection.busy {
            return;
        }
        self.connection.scanning = true;
        cx.notify();
        self.work(
            cx,
            stream_commands::enumerate_devices,
            |this, result, cx| {
                this.connection.scanning = false;
                match result {
                    Ok(devices) => {
                        let current = this.connection.device();
                        let selected = devices
                            .iter()
                            .position(|d| current.is_some_and(|old| old.path == d.path));
                        this.connection.devices = devices;
                        this.connection.selected = selected.unwrap_or_default();
                    }
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
                crate::boot_timing::native_stage("devicesScanned");
            },
        );
    }

    pub(super) fn toggle_connection(&mut self, cx: &mut Context<Self>) {
        if self.connection.busy || self.connection.scanning || self.closing {
            return;
        }
        if self.connection.connected() {
            self.drain(false, cx);
            return;
        }
        let Some(device) = self.connection.device() else {
            self.refresh_devices(cx);
            return;
        };
        let path = device.path.clone();
        let rate = self
            .prefs
            .rate()
            .max(if self.connection.high_rate() { 1 } else { 10 });
        self.backend.sample_rate.store(rate, Ordering::Release);
        self.sync_pd_capture();
        let state = self.backend.clone();
        let out = Output::Native(self.feed.clone());
        self.connection.busy = true;
        cx.notify();
        self.work(
            cx,
            move || stream_commands::connect_device_on_path(path, &state, out),
            move |this, result, cx| {
                this.connection.busy = false;
                match result {
                    Ok(open) => {
                        this.connection.generation = Some(open.generation);
                        let state = this.feed.capture.lock().unwrap();
                        this.connection.disconnect_requested = state.ended || state.failed;
                        drop(state);
                        this.refresh_snapshot(cx);
                        let actual = this.backend.sample_rate.load(Ordering::Acquire);
                        if actual != this.prefs.rate() {
                            this.set("sampleRate", actual, cx);
                        }
                    }
                    Err(e) => {
                        this.alert(this.t("deviceConnectionFailed").replace("{detail}", &e), cx)
                    }
                }
                this.run_pending(cx);
            },
        );
    }

    pub(super) fn change_rate(&mut self, rate: u64, cx: &mut Context<Self>) {
        if self.connection.busy || self.closing || (rate < 10 && !self.connection.high_rate()) {
            return;
        }
        let state = self.backend.clone();
        let generation = self.connection.generation;
        self.connection.busy = true;
        self.dismiss(cx);
        self.work(
            cx,
            move || stream_commands::set_rate(rate, generation, &state),
            |this, result, cx| {
                this.connection.busy = false;
                match result {
                    Ok(_) => this.set(
                        "sampleRate",
                        this.backend.sample_rate.load(Ordering::Acquire),
                        cx,
                    ),
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
                this.run_pending(cx);
            },
        );
    }

    pub(super) fn toggle_record(&mut self, cx: &mut Context<Self>) {
        if self.connection.busy || (self.files.importing && !self.recording) || self.closing {
            return;
        }
        let Some(generation) = self.connection.generation else {
            self.alert(self.t("pleaseConnect"), cx);
            return;
        };
        let start = !self.recording;
        let segment = if start {
            let mut capture = self.feed.capture.lock().unwrap();
            if capture.full() {
                drop(capture);
                self.alert(self.t("limitContinue"), cx);
                return;
            }
            if capture.ended || capture.failed {
                return;
            }
            capture.begin()
        } else {
            0
        };
        let pd_enabled = self.pd_capture_enabled(start);
        let state = self.backend.clone();
        let feed = self.feed.clone();
        self.connection.busy = true;
        cx.notify();
        self.work(
            cx,
            move || {
                let result = stream_commands::set_segment(generation, segment, pd_enabled, &state);
                let boundary = match result {
                    Ok(boundary) => boundary,
                    Err(e) => {
                        if start {
                            feed.capture.lock().unwrap().pause();
                        }
                        return Err(e);
                    }
                };
                if let Err(detail) = feed.wait_through(generation, boundary.after_seq) {
                    return Err(crate::app_error::AppError::new("streamStopped", detail));
                }
                if !start {
                    feed.capture.lock().unwrap().pause();
                }
                Ok(())
            },
            move |this, result, cx| {
                this.connection.busy = false;
                match result {
                    Ok(()) => {
                        if start {
                            this.register_device();
                            this.start_spool();
                        }
                        this.refresh_snapshot(cx);
                        this.sync_pd_capture();
                        if !start {
                            this.connection.pause_requested = false;
                            this.spool(true, cx);
                            this.catch_up(this.pd.generation, None, cx);
                        }
                    }
                    Err(e) => {
                        this.files.pending_import = None;
                        this.connection.disconnect_requested = true;
                        this.alert(this.prefs.error(&e), cx);
                    }
                }
                this.run_pending(cx);
            },
        );
    }

    fn register_device(&self) {
        let Some(device) = self.connection.device() else {
            return;
        };
        let mut capture = self.feed.capture.lock().unwrap();
        let data = &mut capture.data;
        let description = format!(
            "{} ({:04X}:{:04X})",
            device.model_name, device.vid, device.pid
        );
        if !data.source.devices.split(" / ").any(|s| s == description) {
            if !data.source.devices.is_empty() {
                data.source.devices.push_str(" / ");
            }
            data.source.devices.push_str(&description);
        }
        if data.source.points == "mean"
            || (data.source.points.is_empty() && data.source.software.is_empty())
        {
            data.source.points = "mean".into();
        } else {
            data.source.points.clear();
        }
        data.source.software = format!("laPower {}", env!("CARGO_PKG_VERSION"));
        data.nominal_ms = self.prefs.rate() as f64;
    }

    pub(super) fn toggle_temp(&mut self, cx: &mut Context<Self>) {
        if self.connection.temp_busy || self.closing {
            return;
        }
        let on = !self.connection.temp_on;
        if self.prefs.text("tempSource") == "device" {
            if on && !self.connection.connected() {
                self.alert(self.t("pleaseConnect"), cx);
                return;
            }
            self.connection.temp_on = on;
            let mut capture = self.feed.capture.lock().unwrap();
            capture.set_limits(self.prefs.limits(on));
            if let Some(live) = &mut capture.live {
                live[3] = f64::NAN;
            }
            drop(capture);
            self.refresh_snapshot(cx);
            return;
        }
        self.connection.temp_busy = true;
        self.connection.temp_lost = false;
        let state = self.backend.clone();
        let out = Output::Native(self.feed.clone());
        let ip = self.prefs.text("tempIp").to_owned();
        let port = self.prefs.number("tempPort").clamp(1., 65535.) as u16;
        cx.notify();
        self.work(
            cx,
            move || {
                if on {
                    temp_commands::connect(ip, port, &state, out)
                } else {
                    temp_commands::disconnect(&state)
                }
            },
            move |this, result, cx| {
                this.connection.temp_busy = false;
                match result {
                    Ok(_) => {
                        this.connection.temp_on = on && !this.connection.temp_lost;
                        if !this.connection.temp_on {
                            this.clear_temp();
                        }
                        this.refresh_snapshot(cx);
                    }
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
                this.run_pending(cx);
            },
        );
    }

    fn clear_temp(&mut self) {
        self.connection.temp_on = false;
        let mut state = self.feed.capture.lock().unwrap();
        state.set_limits(self.prefs.limits(false));
        state.external = None;
        if let Some(live) = &mut state.live {
            live[3] = f64::NAN;
        }
    }

    pub(super) fn stream_ended(&mut self, end: End, cx: &mut Context<Self>) {
        if self.connection.generation != Some(end.generation) {
            return;
        }
        if let Some(detail) = end.error {
            self.alert(self.t("streamStopped").replace("{detail}", &detail), cx);
        } else if !self.connection.disconnecting {
            self.alert(self.t("deviceConnectionLost"), cx);
        }
        if !self.connection.disconnecting {
            self.connection.disconnect_requested = true;
            self.run_pending(cx);
        }
    }

    pub(super) fn control_event(&mut self, name: &str, value: Value, cx: &mut Context<Self>) {
        match name {
            "temp-disconnected" => {
                self.connection.temp_lost = true;
                self.clear_temp();
                self.refresh_snapshot(cx);
                self.alert(self.t("tempConnectionLost"), cx);
            }
            "stream-error" => {
                if self.connection.generation == value["generation"].as_u64() {
                    self.alert(
                        self.t("streamStopped")
                            .replace("{detail}", value["error"].as_str().unwrap_or("")),
                        cx,
                    );
                    self.connection.disconnect_requested = true;
                    self.run_pending(cx);
                }
            }
            "km003c-high-rate" if value["ok"] == false => {
                self.set("sampleRate", 10, cx);
                self.alert(
                    self.t("highRateFallback")
                        .replace("{detail}", value["message"].as_str().unwrap_or("")),
                    cx,
                );
            }
            "km003c-trigger-progress" | "km003c-pdm-state" => self.protocol_event(name, &value, cx),
            _ => {}
        }
    }

    pub(super) fn request_close(&mut self, cx: &mut Context<Self>) {
        if !self.closing {
            self.open(Panel::Exit, cx);
        }
    }

    pub(super) fn run_pending(&mut self, cx: &mut Context<Self>) {
        if self.connection.busy {
            return;
        }
        if self.closing {
            if !self.connection.temp_busy && !self.files.busy && !self.files.importing {
                self.drain(true, cx);
            }
        } else if self.connection.disconnect_requested {
            self.drain(false, cx);
        } else if self.connection.pause_requested && self.recording {
            self.connection.pause_requested = false;
            self.toggle_record(cx);
        } else if self.files.pending_import.is_some() && !self.files.importing && !self.files.busy {
            self.begin_import(cx);
        }
    }

    fn drain(&mut self, exit: bool, cx: &mut Context<Self>) {
        self.connection.busy = true;
        self.connection.disconnecting = true;
        let state = self.backend.clone();
        let feed = self.feed.clone();
        let generation = self.connection.generation;
        let saved = self.saved.clone();
        let revision = self.save_id;
        let save = exit && !std::mem::take(&mut self.connection.skip_preferences);
        let prefs = self.prefs.clone();
        cx.notify();
        self.work(
            cx,
            move || {
                let shutdown = drain_capture(generation, &state, &feed, &prefs)?;
                let error = if save {
                    saved.write(revision, &prefs).err()
                } else {
                    None
                };
                Ok::<_, String>((shutdown, error))
            },
            move |this, result, cx| {
                this.connection.busy = false;
                this.connection.disconnect_requested = false;
                this.connection.disconnecting = false;
                this.connection.pause_requested = false;
                this.connection.generation = None;
                {
                    let mut state = this.feed.capture.lock().unwrap();
                    state.pause();
                    state.live = None;
                }
                if this.prefs.text("tempSource") == "device" {
                    this.clear_temp();
                }
                this.refresh_snapshot(cx);
                this.protocol.disconnected();
                if generation.is_some() {
                    this.catch_up(this.pd.generation, None, cx);
                    this.pd_divider(this.pd.generation, now_ms(), cx);
                }
                match result {
                    Err(e) => {
                        this.closing = false;
                        this.files.pending_import = None;
                        this.preserve_recovery(cx);
                        this.alert(e, cx);
                    }
                    Ok((_, Some(e))) => {
                        this.closing = false;
                        this.spool(true, cx);
                        this.alert(format!("{}\n{e}", this.t("settingsWriteFailed")), cx);
                        this.open(Panel::UnsavedExit, cx);
                    }
                    Ok((shutdown, None)) if exit && this.closing => {
                        this.connection.busy = true;
                        this.finish_files(shutdown, cx);
                    }
                    Ok(_) => {
                        this.spool(true, cx);
                        this.run_pending(cx);
                    }
                }
            },
        );
    }
}
