// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use km003c::types::PdVersionBasis;

const GROUPS: [(&str, &[&str]); 3] = [
    ("triggerGroupPd", &["pd"]),
    (
        "triggerGroupStandard",
        &["bc", "apple", "ufcs", "qc", "qc3"],
    ),
    (
        "triggerGroupVendor",
        &[
            "vfcp", "fcp", "scp", "afc", "sfcp", "tfcp", "vooc", "svooc", "pe1", "pe2",
        ],
    ),
];

pub(in crate::desktop) fn range(min: u32, max: u32) -> String {
    if min == max {
        format!("{} V", max as f64 / 1000.)
    } else {
        format!("{}–{} V", min as f64 / 1000., max as f64 / 1000.)
    }
}

pub(in crate::desktop) fn state_key(state: DetectionState) -> &'static str {
    match state {
        DetectionState::Supported => "scanSupported",
        DetectionState::Unsupported => "scanUnsupported",
        DetectionState::NotChecked => "scanNotChecked",
        DetectionState::Failed => "scanCheckFailed",
    }
}

pub(in crate::desktop) fn status_key(report: &DetectionReport) -> &'static str {
    match report.completion.as_deref().unwrap_or(&report.phase) {
        "complete" => "scanComplete",
        "partial" => "scanPartial",
        "cancelled" => "triggerCancelled",
        "timeout" => "triggerTimeout",
        "failed" => "scanFailed",
        "extended_scan" => "scanPhaseExtended",
        "fallback" => "scanPhaseFallback",
        "probe" => "scanPhaseProbe",
        "pd_pdo" => "scanPhasePdo",
        "pd_revision" => "scanPhaseRevision",
        "reset" => "scanPhaseReset",
        _ => "scanPhaseStandard",
    }
}

pub(in crate::desktop) fn pdo_kind(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "fixed" => "Fixed",
        "epr_fixed" => "EPR Fixed",
        "pps" => "PPS",
        "avs" => "AVS",
        "spr_avs" => "SPR AVS",
        "epr_avs" => "EPR AVS",
        "ufcs" => "UFCS",
        "battery" => "Battery",
        "variable" => "Variable",
        _ => return None,
    })
}

pub(in crate::desktop) fn voltages(prefs: &Preferences, row: &ProtocolDetection) -> String {
    if row.state != DetectionState::Supported {
        return String::new();
    }
    let mut values = Vec::new();
    for v in &row.voltages {
        if v.volt_min_mv == 0 || v.volt_min_mv > v.volt_max_mv || v.volt_max_mv > 60000 {
            continue;
        }
        let voltage = range(v.volt_min_mv, v.volt_max_mv);
        let label = match v.kind.as_str() {
            "verified" => prefs
                .t("scanVerifiedVoltage")
                .replace("{voltage}", &voltage),
            "fixed" => voltage,
            kind => pdo_kind(kind)
                .map(|name| format!("{name} {voltage}"))
                .unwrap_or(voltage),
        };
        if !values.contains(&label) {
            values.push(label);
        }
    }
    if values.is_empty() {
        prefs.t("scanVoltageUnknown")
    } else {
        values.join("  ·  ")
    }
}

pub(in crate::desktop) fn version(prefs: &Preferences, row: &ProtocolDetection) -> String {
    let mut minimum = row
        .pd_version_inference
        .map(|info| ((info.minimum_major, info.minimum_minor), info.basis));
    if row.id == "pd" && row.source == "probe" && row.state == DetectionState::Supported {
        for v in &row.voltages {
            let (a, b) = (v.volt_min_mv, v.volt_max_mv);
            if a == 0 || a > b {
                continue;
            }
            let next = match v.kind.as_str() {
                "spr_avs" => ((3, 2), PdVersionBasis::SprAvs),
                "avs" if a >= 9000 && a < b && b <= 20000 => ((3, 2), PdVersionBasis::SprAvs),
                "epr_avs" | "epr_fixed" => ((3, 1), PdVersionBasis::Epr),
                "fixed" if b > 20000 => ((3, 1), PdVersionBasis::Epr),
                "pps" => ((3, 0), PdVersionBasis::Pps),
                _ => continue,
            };
            if minimum.is_none_or(|(rev, _)| rev < next.0) {
                minimum = Some(next);
            }
        }
    }
    let meter = row.pd_reported_version.map(|rev| (rev.major, rev.minor));
    let mut label = prefs.t("scanPdVersionUnknown");
    if let Some(((major, minor), feature)) = minimum.filter(|(rev, _)| Some(*rev) > meter) {
        let feature = match feature {
            PdVersionBasis::Pps => "scanPdFeaturePps",
            PdVersionBasis::Epr => "scanPdFeatureEpr",
            PdVersionBasis::SprAvs => "scanPdFeatureSprAvs",
        };
        label = prefs
            .t("scanPdVersionInferred")
            .replace("{revision}", &format!("{major}.{minor}"))
            .replace("{feature}", &prefs.t(feature));
    } else if let Some((major, minor)) = meter {
        label = prefs
            .t("scanPdVersionMeter")
            .replace("{revision}", &format!("{major}.{minor}"));
    }
    if let Some(rev) = &row.pd_revision {
        let exact = prefs
            .t("scanPdVersionExact")
            .replace(
                "{revision}",
                &format!("{}.{}", rev.revision_major, rev.revision_minor),
            )
            .replace(
                "{version}",
                &format!("{}.{}", rev.version_major, rev.version_minor),
            );
        if Some((rev.revision_major, rev.revision_minor)) < meter.max(minimum.map(|(v, _)| v)) {
            return format!(
                "{}   ·   {}",
                label,
                prefs
                    .t("scanPdVersionConflict")
                    .replace("{response}", &exact)
            );
        }
        return exact;
    }
    label
}

impl Desktop {
    fn evidence(&self, row: &ProtocolDetection) -> Div {
        let s = self.skin;
        let source = match row.source.as_str() {
            "scan" => "scanSourceDevice",
            "probe" if row.id == "pd" => "scanSourcePdo",
            "probe" => "scanSourceProbe",
            _ => "scanSourceNone",
        };
        let reason = match row.reason.as_str() {
            "pending" => "scanPending",
            "not_requested" => "scanNotRequested",
            "legacy_pdm" => "scanLegacyPdm",
            "extended_incomplete" => "scanExtendedIncomplete",
            "cancelled" => "triggerCancelled",
            "timeout" => "triggerTimeout",
            "failed" => "scanFailed",
            _ => "scanUnconfirmed",
        };
        col()
            .bg(s.panel)
            .p(s.p(12.))
            .gap(s.p(5.))
            .child(s.label(self.t(source)))
            .when(!row.reason.is_empty(), |b| b.child(s.label(self.t(reason))))
            .child(div().font_family(self.mono()).child(row.detail.clone()))
            .when_some(row.verification.as_ref(), |b, v| {
                b.child(s.label(format!("{}   {}", v.status, v.detail)))
            })
    }

    fn result_row(&self, index: usize, result: &ProtocolDetection, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let color = match result.state {
            DetectionState::Supported => s.good,
            DetectionState::Failed => s.danger,
            _ => s.muted,
        };
        let mut text = voltages(&self.prefs, result);
        if result.id == "pd" {
            text = format!("{}\n{text}", version(&self.prefs, result));
        }
        let selectable = result.state == DetectionState::Supported
            && PROTOCOLS.iter().any(|(id, _)| *id == result.id)
            && self.protocol.running.is_none();
        let mode = result.id.clone();
        let expanded = self.protocol.evidence == Some(index);
        let compact = self.size.width < 660. || (800.0..1040.0).contains(&self.size.width);
        let mut title = row()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .gap(s.p(8.))
            .flex_wrap()
            .min_h(s.p(31.))
            .child(
                div()
                    .w(s.p(86.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(result.label.clone()),
            )
            .child(
                row()
                    .min_w(s.p(if self.prefs.locale == "en" { 100. } else { 74. }))
                    .child(s.badge(self.t(state_key(result.state)), color)),
            );
        if compact {
            title = title.child(spacer());
        } else {
            title = title.child(s.label(text.clone()).flex_1().min_w_0());
        }
        let actions = row()
            .gap(s.p(5.))
            .child(
                s.button(
                    ("evidence", index),
                    "",
                    self.t("scanEvidence"),
                    active(expanded),
                )
                .h(s.p(28.))
                .px(s.p(8.))
                .gap(s.p(4.))
                .child(s.chevron(expanded))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.protocol.evidence = (!expanded).then_some(index);
                    cx.notify();
                })),
            )
            .when(selectable, |b| {
                b.child(
                    s.button(
                        ("use", index),
                        "",
                        self.t("triggerUseProtocol"),
                        Kind::Plain,
                    )
                    .h(s.p(28.))
                    .px(s.p(8.))
                    .text_color(s.hot)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.populate(&mode, 1, 5000, 3000);
                        cx.notify();
                    })),
                )
            });
        col()
            .flex_none()
            .border_t_1()
            .border_color(s.grid)
            .child(
                col()
                    .gap(s.p(4.))
                    .px(s.p(12.))
                    .py(s.p(6.))
                    .child(title.child(actions))
                    .when(compact && !text.is_empty(), |b| b.child(s.label(text))),
            )
            .when(expanded, |b| b.child(self.evidence(result)))
    }

    pub(super) fn detection_view(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let ready = self.control_ready(true);
        let mut controls = row()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .gap(s.p(7.))
            .flex_wrap();
        for (full, key) in [(false, "scan"), (true, "fullScan")] {
            controls = controls.child(
                s.button(
                    key,
                    if full { "" } else { "heart-pulse" },
                    self.t(key),
                    enabled(ready, if full { Kind::Plain } else { Kind::Primary }),
                )
                .when(!ready, |b| b.bg(s.panel).border_color(s.grid))
                .when(ready, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| this.open(Panel::Scan(full), cx)))
                }),
            );
        }
        let can_export = self.protocol.running.is_none()
            && self
                .protocol
                .report
                .as_ref()
                .is_some_and(|r| r.completion.is_some() && !r.results.is_empty());
        controls = controls.child(spacer()).child(
            s.button(
                "protocol-report",
                "arrow-export",
                self.t("protocolReportExport"),
                enabled(can_export, Kind::Plain),
            )
            .when(can_export, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.open_protocol_report(cx)))
            }),
        );
        let mut content = col().gap(s.p(11.)).flex_none().child(controls).child(
            row()
                .gap(s.p(7.))
                .child(s.icon("info", 16.).text_color(s.danger))
                .child(s.label(self.t("scanDisconnectLoad")).text_color(s.danger)),
        );
        let Some(report) = self.protocol.report.as_ref() else {
            for (title, hint) in [("scan", "scanHint"), ("fullScan", "fullScanHint")] {
                content = content.child(
                    col()
                        .gap(s.p(6.))
                        .p(s.p(14.))
                        .rounded(s.p(9.))
                        .bg(s.panel)
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(self.t(title)))
                        .child(s.label(self.t(hint)).line_height(relative(1.55))),
                );
            }
            return content;
        };
        content = content.child(
            row()
                .gap(s.p(12.))
                .child(s.heading(self.t(status_key(report))))
                .child(s.label(report.active.clone().unwrap_or_default()))
                .child(spacer())
                .child(s.label(format!("{:.1} s", report.elapsed_ms as f64 / 1000.))),
        );
        if let Some(verification) = &report.reset_verification {
            let verified = verification.status == "verified";
            content = content.child(
                div()
                    .text_color(if verified { s.good } else { s.danger })
                    .child(self.t(if verified {
                        "triggerResetVerified"
                    } else {
                        "triggerResetUnconfirmed"
                    }))
                    .when_some(verification.measured_mv, |b, mv| {
                        b.child(format!("   ·   {mv} mV"))
                    }),
            );
        }
        for (heading, group) in GROUPS {
            let mut results = report
                .results
                .iter()
                .enumerate()
                .filter(|(_, r)| group.contains(&r.id.as_str()))
                .peekable();
            if results.peek().is_none() {
                continue;
            }
            content = content.child(
                s.card()
                    .flex_none()
                    .rounded(s.p(9.))
                    .child(
                        div()
                            .bg(s.panel)
                            .px(s.p(12.))
                            .py(s.p(8.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t(heading)),
                    )
                    .children(results.map(|(index, result)| self.result_row(index, result, cx))),
            );
        }
        if !report.diagnostics.is_empty() {
            content = content
                .child(s.heading(self.t("scanDiagnostics")))
                .child(s.label(report.diagnostics.join("\n")));
        }
        content
    }
}
