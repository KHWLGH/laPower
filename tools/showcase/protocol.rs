// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Populate the form and command history without submitting any CDC requests.
use super::*;

impl Desktop {
    pub(in crate::desktop) fn populate_protocol(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::Result<()> {
        let report: DetectionReport = serde_json::from_str(include_str!("detection.json"))?;
        self.protocol.pdm = true;
        self.protocol.context = report.context.clone();
        self.protocol.pdos = report.pdos.clone();
        self.protocol.scan_meta = "POWER-Z KM003C    ·    2026-10-04 12:00".into();
        self.protocol.report = Some(report);
        self.fill_pdo(3, cx);

        for (time, elapsed, command, reply) in [
            (
                "12:00:00",
                127,
                Command::PdmOpen {
                    config: Some(self.config()),
                },
                "PDM 1.1",
            ),
            (
                "12:00:01",
                200,
                Command::List { plus: false },
                "PD · QC 2.0 · QC 3.0 · AFC · FCP · Apple",
            ),
            (
                "12:00:03",
                83,
                Command::PdPdo,
                "5 V / 9 V / 12 V / 15 V / 20 V / PPS / SPR AVS",
            ),
            (
                "12:01:00",
                105,
                Command::PdReq {
                    position: 4,
                    volt_mv: None,
                    cur_ma: Some(3000),
                },
                "PDO #4 · 15 V / 3 A",
            ),
        ] {
            self.protocol.history.push_front(Entry {
                time: time.into(),
                elapsed,
                status: "triggerHistorySuccess",
                reply: reply.into(),
                ..Entry::new(&command)
            });
        }
        Ok(())
    }
}
