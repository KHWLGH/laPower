// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! GPUI startup stages on a single monotonic clock.
use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static STAGES: Mutex<Stages> = Mutex::new(Stages(BTreeMap::new()));

struct Stages(BTreeMap<&'static str, u64>);

impl Stages {
    // appReady includes both enumeration and a presented frame, in either order.
    fn record(&mut self, name: &'static str, time: u64) -> bool {
        self.0.entry(name).or_insert(time);
        if self.0.contains_key("appReady")
            || !self.0.contains_key("devicesScanned")
            || !self.0.contains_key("nativeFrameReady")
        {
            return false;
        }
        self.0.insert("appReady", time);
        true
    }
}

pub fn record_process_start() {
    mark("process_start");
}

pub(crate) fn mark(stage: &'static str) {
    if !cfg!(debug_assertions) {
        return;
    }
    let mut stages = STAGES.lock().unwrap();
    if !stages.record(stage, START.elapsed().as_millis() as u64) {
        return;
    }
    let report = serde_json::json!({"stagesMs": stages.0, "debugBuild": true});
    drop(stages);
    let Some(dir) = std::env::var_os("LAPOWER_BOOT_REPORT_DIR")
        .or_else(|| std::env::var_os("LAPOWER_PROFILE_DIR"))
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::config_dir().map(|dir| dir.join("io.github.khwlgh.lapower")))
    else {
        return;
    };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer_pretty(&mut tmp, &report)?;
        tmp.persist(dir.join("boot-timing.json"))?;
        Ok(())
    };
    if let Err(error) = write() {
        eprintln!("Cannot save startup timing: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_ready_waits_for_both_milestones_and_is_written_once() {
        for (first, second) in [
            ("nativeFrameReady", "devicesScanned"),
            ("devicesScanned", "nativeFrameReady"),
        ] {
            let mut stages = Stages(BTreeMap::new());
            assert!(!stages.record(first, 10));
            assert!(!stages.record(first, 15));
            assert!(stages.record(second, 20));
            assert!(!stages.record(second, 25));
            assert_eq!(stages.0["appReady"], 20);
            assert_eq!(stages.0[first], 10);
        }
    }
}
