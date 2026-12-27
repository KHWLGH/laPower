// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::video_export::protocol::Sheet;
use km003c::{types::DetectionState, TriggerPdo};
use protocol::detection;
use std::path::Path;

fn trim_metric(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

fn parameters(pdo: &TriggerPdo) -> [String; 5] {
    let current = pdo.cur_ma.filter(|&v| v > 0 && pdo.kind != "battery");
    let amps = current
        .map(|value| {
            let suffix = if matches!(pdo.kind.as_str(), "epr_avs" | "avs") {
                "†"
            } else {
                ""
            };
            format!("{} A{suffix}", trim_metric(value as f64 / 1000., 3))
        })
        .unwrap_or_else(|| "—".into());
    let watts = if let Some(w) = pdo.max_power_mw.filter(|&w| w > 0) {
        format!("{} W", trim_metric(w as f64 / 1000., 3))
    } else if let Some(ma) = current.filter(|_| {
        pdo.volt_max_mv > 0
            && matches!(
                pdo.kind.as_str(),
                "fixed" | "epr_fixed" | "pps" | "variable" | "spr_avs"
            )
    }) {
        format!(
            "{} W*",
            trim_metric(pdo.volt_max_mv as f64 * ma as f64 / 1e6, 2)
        )
    } else {
        "—".into()
    };
    [
        pdo.position.to_string(),
        detection::pdo_kind(&pdo.kind)
            .unwrap_or(&pdo.kind)
            .to_owned(),
        detection::range(pdo.volt_min_mv, pdo.volt_max_mv),
        amps,
        watts,
    ]
}

pub(in crate::desktop) fn save(
    report: &DetectionReport,
    metadata: String,
    prefs: &Preferences,
    options: &VideoOptions,
    path: &Path,
) -> Result<(), String> {
    let t = |key| prefs.t(key);
    let mut context = format!(
        "FW {}   ·   PDM {}   ·   {:.1} s",
        report.context.firmware_version.as_deref().unwrap_or("—"),
        report
            .context
            .pdm_version
            .as_deref()
            .or(report.pdm_version.as_deref())
            .unwrap_or("—"),
        report.elapsed_ms as f64 / 1000.
    );
    if let Some(config) = &report.context.applied_pdm {
        context.push_str(&format!(
            "   ·   type={}   em={}   sink={}",
            config.pd_type, config.em, config.sink
        ));
    }
    if let Some(reset) = &report.reset_verification {
        let key = if reset.status == "verified" {
            "triggerResetVerified"
        } else {
            "triggerResetUnconfirmed"
        };
        context.push_str(&format!("   ·   {}", t(key)));
        if let Some(mv) = reset.measured_mv {
            context.push_str(&format!(" ({} V)", trim_metric(mv as f64 / 1000., 3)));
        }
    }
    let results = report
        .results
        .iter()
        .map(|item| {
            let mut details = Vec::new();
            if item.id == "pd" {
                details.push(detection::version(prefs, item));
            }
            let volts = detection::voltages(prefs, item);
            if !volts.is_empty() {
                details.push(volts);
            }
            (
                item.label.clone(),
                t(detection::state_key(item.state)),
                details.join("  ·  "),
                item.state == DetectionState::Supported,
            )
        })
        .collect();
    let sheet = Sheet {
        title: format!("laPower   /   {}", t("protocolReportTitle")),
        metadata,
        status: t(detection::status_key(report)),
        context,
        results,
        pdo_title: t("protocolReportPdoTitle"),
        pdo_scope: t("protocolReportPdoScope"),
        columns: [
            "#".into(),
            t("protocolReportPdoType"),
            t("voltage"),
            t("current"),
            t("power"),
        ],
        pdos: report
            .pdos
            .iter()
            .filter(|p| p.protocol == "pd")
            .map(parameters)
            .collect(),
        empty: t("protocolReportNoPdos"),
        note: t("protocolReportPowerNote"),
        warning: if report.completion.as_deref() == Some("complete") {
            String::new()
        } else {
            t("protocolReportIncomplete")
        },
        overflow: t("protocolReportOverflow"),
    };
    let mut colors = palette(prefs, options.theme);
    let skin = Skin::palette(prefs, options.theme == Theme::Dark);
    colors.accent = color_hex(skin.warn).to_ascii_lowercase();
    sheet
        .save(options, &colors, path)
        .map_err(|e| t("protocolReportFailed").replace("{detail}", &e))
}
