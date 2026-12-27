// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use km003c::types::PdVersionBasis;

/// Exact 3-group membership aligned with the original WebView (`22dbc30`):
/// PD (featured full-width), Standard (4 protocols), Vendor (11 protocols including UFCS).
const GROUPS: [(&str, &[&str]); 3] = [
    ("triggerGroupPd", &["pd"]),
    ("triggerGroupStandard", &["qc", "qc3", "apple", "bc"]),
    (
        "triggerGroupVendor",
        &[
            "afc", "fcp", "ufcs", "vfcp", "scp", "sfcp", "tfcp", "vooc", "svooc", "pe1", "pe2",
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

fn voltage_chips(prefs: &Preferences, row: &ProtocolDetection) -> Vec<String> {
    if row.state != DetectionState::Supported {
        return Vec::new();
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
    values
}

pub(in crate::desktop) fn voltages(prefs: &Preferences, row: &ProtocolDetection) -> String {
    if row.state != DetectionState::Supported {
        return String::new();
    }
    let values = voltage_chips(prefs, row);
    if values.is_empty() {
        prefs.t("scanVoltageUnknown")
    } else {
        values.join(" · ")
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
                "{} · {}",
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

fn active_protocol_label(report: &DetectionReport) -> Option<String> {
    let active_id = report.active.as_deref().filter(|id| !id.is_empty())?;
    report
        .results
        .iter()
        .find(|r| r.id == active_id)
        .map(|r| r.label.clone())
        .or_else(|| {
            PROTOCOLS
                .iter()
                .find(|(id, _)| *id == active_id)
                .map(|(_, label)| (*label).to_owned())
        })
        .or_else(|| Some(active_id.to_uppercase()))
}

impl Desktop {
    fn evidence(&self, result: &ProtocolDetection) -> Div {
        let s = self.skin;
        let source = match result.source.as_str() {
            "scan" => "scanSourceDevice",
            "probe" if result.id == "pd" => "scanSourcePdo",
            "probe" => "scanSourceProbe",
            _ => "scanSourceNone",
        };
        let reason = match result.reason.as_str() {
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
            .w_full()
            .min_w_0()
            .bg(s.plot_bg)
            .px(s.p(10.))
            .py(s.p(7.))
            .gap(s.p(3.))
            .child(
                row()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap(s.p(6.))
                    .child(s.label(self.t(source)).text_size(s.p(11.)))
                    .when(!result.reason.is_empty(), |b| {
                        b.child(
                            s.label(self.t(reason))
                                .min_w_0()
                                .text_size(s.p(11.))
                                .text_color(s.faint),
                        )
                    }),
            )
            .when(!result.detail.is_empty(), |b| {
                b.child(
                    div()
                        .id(SharedString::from(format!("evidence-detail-{}", result.id)))
                        .w_full()
                        .min_w_0()
                        .max_h(s.p(140.))
                        .overflow_y_scroll()
                        .child(
                            self.num(result.detail.clone())
                                .w_full()
                                .min_w_0()
                                .text_size(s.p(11.))
                                .text_color(s.ink),
                        ),
                )
            })
            .when_some(result.verification.as_ref(), |b, v| {
                b.child(
                    s.label(format!("{} · {}", v.status, v.detail))
                        .w_full()
                        .min_w_0()
                        .text_size(s.p(11.)),
                )
            })
    }

    fn voltage_chip_strip(&self, result: &ProtocolDetection) -> Option<Div> {
        let s = self.skin;
        let chips = voltage_chips(&self.prefs, result);
        if chips.is_empty() && result.state != DetectionState::Supported {
            return None;
        }
        if chips.is_empty() {
            return Some(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(s.p(11.))
                    .text_color(s.faint)
                    .child(self.t("scanVoltageUnknown")),
            );
        }
        let mut strip = row().w_full().min_w_0().flex_wrap().gap(s.p(4.));
        for chip in chips {
            strip = strip.child(
                row()
                    .flex_none()
                    .h(s.p(20.))
                    .px(s.p(6.))
                    .rounded(s.p(4.))
                    .bg(s.surface)
                    .border_1()
                    .border_color(s.grid)
                    .child(self.num(chip).text_size(s.p(11.)).text_color(s.ink)),
            );
        }
        Some(strip)
    }

    fn card_footer(
        &self,
        result: &ProtocolDetection,
        expanded: bool,
        compact_inline: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let s = self.skin;
        let has_evidence = !result.reason.is_empty() || !result.detail.is_empty();
        let can_select = result.state == DetectionState::Supported
            && PROTOCOLS.iter().any(|(id, _)| *id == result.id);
        let ready = self.protocol.running.is_none();
        if !has_evidence && !can_select {
            return None;
        }
        let id_ev = result.id.clone();
        let id_use = result.id.clone();
        let mut footer = row()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .flex_none()
            .gap(s.p(4.))
            .when(!compact_inline, |b| b.w_full().min_w_0().justify_between());
        if has_evidence {
            footer = footer.child(
                s.button(
                    SharedString::from(format!("evidence-{}", result.id)),
                    "",
                    self.t("scanEvidence"),
                    Kind::Flat,
                )
                .h(s.p(22.))
                .px(s.p(5.))
                .gap(s.p(3.))
                .text_size(s.p(11.))
                .text_color(if expanded { s.ink } else { s.muted })
                .child(s.chevron(expanded))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.protocol.evidence.remove(&id_ev) {
                        this.protocol.evidence.insert(id_ev.clone());
                    }
                    cx.notify();
                })),
            );
        }
        if can_select {
            footer = footer.child(
                s.button(
                    SharedString::from(format!("use-{}", result.id)),
                    "",
                    self.t("triggerUseProtocol"),
                    enabled(ready, Kind::Flat),
                )
                .h(s.p(22.))
                .px(s.p(5.))
                .text_size(s.p(11.))
                .when(ready, |b| {
                    b.text_color(s.hot)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.populate(&id_use, 1, 5000, 3000);
                            cx.notify();
                        }))
                })
                .when(!ready, |b| {
                    b.tooltip(shell::tip(self.t("triggerHistoryRunning")))
                }),
            );
        }
        Some(footer)
    }

    /// Unified protocol card cleanly distinguishing all 5 states (`checking`, `supported`,
    /// `unsupported`, `not_checked`, `failed`) with zero jumping during live scans.
    fn protocol_card(
        &self,
        result: &ProtocolDetection,
        report: &DetectionReport,
        featured: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        let checking =
            report.completion.is_none() && report.active.as_deref() == Some(result.id.as_str());
        let expanded = self.protocol.evidence.contains(&result.id);

        let (state_text, badge_color, border, bg, title_color) = if checking {
            (self.t("triggerHistoryRunning"), s.hot, s.hot, s.tint, s.ink)
        } else {
            match result.state {
                DetectionState::Supported => {
                    (self.t("scanSupported"), s.ok, s.line, s.panel, s.ink)
                }
                DetectionState::Failed => (
                    self.t("scanCheckFailed"),
                    s.danger,
                    s.danger.opacity(0.35),
                    s.panel,
                    s.ink,
                ),
                DetectionState::Unsupported => (
                    self.t("scanUnsupported"),
                    s.warn,
                    s.grid,
                    s.surface,
                    s.muted,
                ),
                DetectionState::NotChecked => (
                    self.t("scanNotChecked"),
                    s.faint,
                    s.grid,
                    s.surface.opacity(0.55),
                    s.muted,
                ),
            }
        };

        let show_pd_version = result.id == "pd"
            && (result.pd_revision.is_some()
                || result.pd_reported_version.is_some()
                || result.pd_version_inference.is_some()
                || report.completion.is_some());
        let pd_ver = show_pd_version.then(|| version(&self.prefs, result));
        let chips = self.voltage_chip_strip(result);

        let mut card = col()
            .flex_1()
            .min_w_0()
            .rounded(s.p(7.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .overflow_hidden();

        if featured {
            let footer = self.card_footer(result, expanded, true, cx);
            let compact_pd = self.protocol_pane_width() < 640.;
            let heading_left = row()
                .min_w_0()
                .flex_1()
                .flex_wrap()
                .gap(s.p(8.))
                .child(
                    div()
                        .flex_none()
                        .text_size(s.p(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(title_color)
                        .child(result.label.clone()),
                )
                .child(
                    s.badge(state_text, badge_color)
                        .h(s.p(18.))
                        .text_size(s.p(10.5)),
                )
                .when(!compact_pd, |b| {
                    b.when_some(pd_ver.clone(), |b, ver| {
                        b.child(
                            div()
                                .min_w_0()
                                .text_size(s.p(11.5))
                                .text_color(s.muted)
                                .child(ver),
                        )
                    })
                });
            card = card.child(
                col()
                    .w_full()
                    .min_w_0()
                    .px(s.p(12.))
                    .py(s.p(9.))
                    .gap(s.p(6.))
                    .child(
                        row()
                            .w_full()
                            .min_w_0()
                            .justify_between()
                            .gap(s.p(8.))
                            .child(heading_left)
                            .when_some(footer, |b, actions| b.child(actions)),
                    )
                    .when(compact_pd, |b| {
                        b.when_some(pd_ver, |b, ver| {
                            b.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_size(s.p(11.5))
                                    .text_color(s.muted)
                                    .child(ver),
                            )
                        })
                    })
                    .when_some(chips, |b, strip| b.child(strip)),
            );
        } else {
            let footer = self.card_footer(result, expanded, false, cx);
            card = card.child(
                col()
                    .w_full()
                    .min_w_0()
                    .min_h(s.p(88.))
                    .px(s.p(10.))
                    .py(s.p(8.))
                    .gap(s.p(6.))
                    .child(
                        row()
                            .w_full()
                            .min_w_0()
                            .justify_between()
                            .gap(s.p(6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(s.p(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(title_color)
                                    .child(result.label.clone()),
                            )
                            .child(
                                s.badge(state_text, badge_color)
                                    .h(s.p(18.))
                                    .px(s.p(5.))
                                    .text_size(s.p(10.5)),
                            ),
                    )
                    .when_some(chips, |b, strip| b.child(strip))
                    .when_some(footer, |b, actions| b.child(actions.mt_auto())),
            );
        }

        card.when(expanded, |b| {
            b.child(s.hairline_h().bg(s.grid))
                .child(self.evidence(result))
        })
    }

    fn diagnostics_text(&self, report: &DetectionReport) -> String {
        let mut lines = Vec::new();
        let fw = report
            .context
            .firmware_version
            .as_deref()
            .or(self.protocol.context.firmware_version.as_deref())
            .map(str::to_owned)
            .unwrap_or_else(|| self.t("unknown"));
        lines.push(format!("{}  {fw}", self.t("triggerFirmware")));
        if let Some(diag) = report
            .context
            .firmware_diagnostic
            .as_deref()
            .filter(|v| !v.is_empty())
        {
            lines.push(diag.to_owned());
        }
        if let Some(pdm) = report.pdm_version.as_deref().filter(|v| !v.is_empty()) {
            lines.push(format!("PDM  {pdm}"));
        }
        if let Some(applied) = report.context.applied_pdm.as_ref().or(self
            .protocol
            .context
            .applied_pdm
            .as_ref())
        {
            lines.push(format!(
                "type={}, em={}, sink={}",
                applied.pd_type, applied.em, applied.sink
            ));
        } else {
            lines.push(self.t("triggerConfigUnknown"));
        }
        if let Some(v) = &report.reset_verification {
            let key = if v.status == "verified" {
                "triggerResetVerified"
            } else {
                "triggerResetUnconfirmed"
            };
            let measured = v
                .measured_mv
                .map(|mv| format!("{mv} mV"))
                .unwrap_or_else(|| "—".into());
            lines.push(format!("{} · {measured} · {}", self.t(key), v.detail));
        }
        for line in &report.diagnostics {
            if !line.trim().is_empty() {
                lines.push(line.clone());
            }
        }
        lines.join("\n")
    }

    pub(super) fn detection_view(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let ready = self.control_ready(true);
        let disabled_hint = self.control_disabled_reason(true);
        let scanning = self.protocol.scanning;
        let report = self.protocol.report.as_ref();

        // Single clean WebView-aligned header row: title + warning + status on left, actions on right.
        let mut head_left = row()
            .min_w_0()
            .flex_wrap()
            .gap(s.p(8.))
            .child(s.heading(self.t("triggerModeDetection")))
            .child(
                row()
                    .flex_none()
                    .gap(s.p(4.))
                    .child(s.icon("info", 13.).text_color(s.warn))
                    .child(
                        s.label(self.t("scanDisconnectLoad"))
                            .text_size(s.p(11.5))
                            .text_color(s.muted),
                    ),
            );

        if let Some(report) = report {
            let mut status_text = self.t(status_key(report));
            if report.completion.is_none() {
                if let Some(active) = active_protocol_label(report) {
                    status_text.push_str(&format!(" · {active}"));
                }
            }
            let badge_color = match report.completion.as_deref() {
                Some("complete") => s.ok,
                Some("partial" | "cancelled") => s.warn,
                Some("failed" | "timeout") => s.danger,
                _ => s.hot,
            };
            head_left = head_left
                .child(s.badge(status_text, badge_color).h(s.p(20.)))
                .child(
                    self.num(format!("{:.1} s", report.elapsed_ms as f64 / 1000.))
                        .text_size(s.p(11.5))
                        .text_color(s.faint),
                );
        } else if scanning {
            head_left = head_left.child(s.badge(self.t("scanPhaseStandard"), s.hot).h(s.p(20.)));
        }

        let can_export = self.protocol.running.is_none()
            && !scanning
            && report.is_some_and(|r| r.completion.is_some() && !r.results.is_empty());

        let mut head_actions = row()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .flex_none()
            .flex_wrap()
            .gap(s.p(6.));
        if scanning {
            head_actions = head_actions.child(
                s.button("scan-cancel", "dismiss", self.t("cancel"), Kind::Danger)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_command(cx))),
            );
        }
        for (full, key) in [(false, "scan"), (true, "fullScan")] {
            head_actions = head_actions.child(
                s.button(
                    key,
                    if full { "" } else { "search" },
                    self.t(key),
                    enabled(ready, if full { Kind::Plain } else { Kind::Primary }),
                )
                .when(!ready, |b| {
                    b.bg(s.bg)
                        .border_color(s.grid)
                        .when_some(disabled_hint, |b, reason| {
                            b.tooltip(shell::tip(self.t(reason)))
                        })
                })
                .when(ready, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| this.open(Panel::Scan(full), cx)))
                }),
            );
        }
        head_actions = head_actions.child(
            s.button(
                "protocol-report",
                "arrow-export",
                self.t("protocolReportExport"),
                enabled(can_export, Kind::Plain),
            )
            .when(!can_export, |b| b.bg(s.bg).border_color(s.grid))
            .when(can_export, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.open_protocol_report(cx)))
            }),
        );

        let header = row()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap(s.p(8.))
            .child(head_left)
            .child(head_actions);

        let mut content = col()
            .w_full()
            .min_w_0()
            .gap(s.p(10.))
            .flex_none()
            .child(header);
        let pane_w = self.protocol_pane_width();

        let Some(report) = report else {
            if scanning {
                return content.child(
                    row()
                        .w_full()
                        .min_w_0()
                        .gap(s.p(8.))
                        .pt(s.p(12.))
                        .border_t_1()
                        .border_color(s.grid)
                        .child(s.dot(s.hot))
                        .child(
                            s.label(self.t("scanPhaseStandard"))
                                .text_size(s.p(12.))
                                .text_color(s.muted),
                        ),
                );
            }
            let stacked = pane_w < 540.;
            let blocks =
                [("scan", "scanHint"), ("fullScan", "fullScanHint")].map(|(title, hint)| {
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(s.p(4.))
                        .child(
                            div()
                                .text_size(s.p(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(s.ink)
                                .child(self.t(title)),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(s.p(12.))
                                .text_color(s.muted)
                                .line_height(relative(1.55))
                                .child(self.t(hint)),
                        )
                });
            let [first, second] = blocks;
            return content.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_none()
                    .pt(s.p(12.))
                    .border_t_1()
                    .border_color(s.grid)
                    .gap(s.p(if stacked { 14. } else { 24. }))
                    .when(stacked, |b| b.flex_col())
                    .child(first)
                    .child(second),
            );
        };

        if let Some(verification) = &report.reset_verification {
            let verified = verification.status == "verified";
            let mut text = self.t(if verified {
                "triggerResetVerified"
            } else {
                "triggerResetUnconfirmed"
            });
            if let Some(mv) = verification.measured_mv {
                text.push_str(&format!(" · {mv} mV"));
            }
            content = content.child(
                row()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .gap(s.p(6.))
                    .child(s.dot(if verified { s.ok } else { s.danger }))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(s.p(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if verified { s.ok } else { s.danger })
                            .child(text),
                    ),
            );
        }

        // Responsive 1–4 equal columns computed from scaled logical pane width (~185px/col).
        let cols = if pane_w >= 780. {
            4
        } else if pane_w >= 580. {
            3
        } else if pane_w >= 380. {
            2
        } else {
            1
        };

        for (heading, group) in GROUPS {
            let mut items: Vec<&ProtocolDetection> = report
                .results
                .iter()
                .filter(|r| group.contains(&r.id.as_str()))
                .collect();
            if items.is_empty() {
                continue;
            }
            items.sort_by_key(|r| {
                group
                    .iter()
                    .position(|id| *id == r.id.as_str())
                    .unwrap_or(group.len())
            });
            let supported_count = items
                .iter()
                .filter(|r| r.state == DetectionState::Supported)
                .count();
            let mut section = col().w_full().min_w_0().flex_none().gap(s.p(6.)).child(
                row()
                    .w_full()
                    .min_w_0()
                    .gap(s.p(6.))
                    .child(s.section_label(self.t(heading)))
                    .child(
                        self.num(format!("{supported_count}/{}", items.len()))
                            .text_size(s.p(11.))
                            .text_color(s.faint),
                    ),
            );
            if group == ["pd"] {
                for result in items {
                    section = section.child(self.protocol_card(result, report, true, cx));
                }
            } else {
                for chunk in items.chunks(cols) {
                    let mut line = row()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap(s.p(8.))
                        .flex_none();
                    for &result in chunk {
                        line = line.child(self.protocol_card(result, report, false, cx));
                    }
                    for _ in chunk.len()..cols {
                        line = line.child(div().flex_1().min_w_0());
                    }
                    section = section.child(line);
                }
            }
            content = content.child(section);
        }

        // Default-collapsed `Scan diagnostics` drawer matching WebView `<details>`.
        let diag_text = self.diagnostics_text(report);
        if !diag_text.is_empty() {
            let open = self.protocol.diagnostics_open;
            content = content.child(
                col()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .pt(s.p(4.))
                    .border_t_1()
                    .border_color(s.grid)
                    .gap(s.p(6.))
                    .child(
                        s.button(
                            "scan-diagnostics",
                            "",
                            self.t("scanDiagnostics"),
                            Kind::Flat,
                        )
                        .reveal_on_tab(&self.protocol.controls_scroll)
                        .justify_start()
                        .h(s.p(24.))
                        .px(s.p(4.))
                        .gap(s.p(4.))
                        .text_size(s.p(11.5))
                        .text_color(s.muted)
                        .child(s.chevron(open))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.protocol.diagnostics_open = !this.protocol.diagnostics_open;
                            cx.notify();
                        })),
                    )
                    .when(open, |b| {
                        b.child(
                            div()
                                .id("scan-diagnostics-body")
                                .w_full()
                                .min_w_0()
                                .max_h(s.p(160.))
                                .overflow_y_scroll()
                                .p(s.p(10.))
                                .rounded(s.p(6.))
                                .bg(s.plot_bg)
                                .child(
                                    self.num(diag_text)
                                        .w_full()
                                        .min_w_0()
                                        .text_size(s.p(11.))
                                        .text_color(s.muted),
                                ),
                        )
                    }),
            );
        }
        content
    }
}
