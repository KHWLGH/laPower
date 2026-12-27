// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use km003c::types::PdVersionBasis;

const ORDER: [&str; 16] = [
    "pd", "bc", "apple", "ufcs", "qc", "qc3", "vfcp", "fcp", "scp", "afc", "sfcp", "tfcp", "vooc",
    "svooc", "pe1", "pe2",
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
            .bg(s.plot_bg)
            .px(s.p(12.))
            .py(s.p(8.))
            .gap(s.p(3.))
            .child(
                row()
                    .gap(s.p(8.))
                    .child(s.label(self.t(source)).text_size(s.p(11.)))
                    .when(!result.reason.is_empty(), |b| {
                        b.child(
                            s.label(self.t(reason))
                                .text_size(s.p(11.))
                                .text_color(s.faint),
                        )
                    }),
            )
            .child(
                self.num(result.detail.clone())
                    .text_size(s.p(11.5))
                    .text_color(s.ink),
            )
            .when_some(result.verification.as_ref(), |b, v| {
                b.child(
                    s.label(format!("{} · {}", v.status, v.detail))
                        .text_size(s.p(11.)),
                )
            })
    }

    fn protocol_actions(
        &self,
        index: usize,
        result: &ProtocolDetection,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        let selectable = result.state == DetectionState::Supported
            && PROTOCOLS.iter().any(|(id, _)| *id == result.id)
            && self.protocol.running.is_none();
        let mode = result.id.clone();
        row()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .flex_none()
            .gap(s.p(2.))
            .child(
                s.button(("evidence", index), "", self.t("scanEvidence"), Kind::Flat)
                    .h(s.p(22.))
                    .px(s.p(6.))
                    .gap(s.p(3.))
                    .text_size(s.p(11.))
                    .text_color(if expanded { s.ink } else { s.faint })
                    .child(s.chevron(expanded))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.protocol.evidence = (!expanded).then_some(index);
                        cx.notify();
                    })),
            )
            .when(selectable, |b| {
                b.child(
                    s.button(("use", index), "", self.t("triggerUseProtocol"), Kind::Flat)
                        .h(s.p(22.))
                        .px(s.p(6.))
                        .text_size(s.p(11.))
                        .text_color(s.hot)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.populate(&mode, 1, 5000, 3000);
                            cx.notify();
                        })),
                )
            })
    }

    /// Calm neutral card for Supported or Failed protocols (zero green border/bar/pill over-encoding).
    fn active_protocol_card(
        &self,
        index: usize,
        result: &ProtocolDetection,
        featured: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        let supported = result.state == DetectionState::Supported;
        let dot_color = if supported { s.ok } else { s.danger };
        let summary = voltages(&self.prefs, result);
        let pd_ver = (result.id == "pd").then(|| version(&self.prefs, result));
        let expanded = self.protocol.evidence == Some(index);
        let actions = self.protocol_actions(index, result, expanded, cx);

        let mut card = s.card().flex_1().min_w_0();
        if featured {
            card = card.child(
                col()
                    .px(s.p(14.))
                    .py(s.p(10.))
                    .gap(s.p(5.))
                    .child(
                        row()
                            .gap(s.p(8.))
                            .flex_wrap()
                            .child(s.dot(dot_color))
                            .child(
                                div()
                                    .text_size(s.p(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(s.ink)
                                    .child(result.label.clone()),
                            )
                            .when_some(pd_ver, |b, ver| {
                                b.child(div().text_size(s.p(11.5)).text_color(s.muted).child(ver))
                            })
                            .when(!supported, |b| {
                                b.child(
                                    div()
                                        .text_size(s.p(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(s.danger)
                                        .child(self.t(state_key(result.state))),
                                )
                            })
                            .child(spacer())
                            .child(actions),
                    )
                    .when(!summary.is_empty(), |b| {
                        b.child(
                            self.num(summary)
                                .pl(s.p(14.))
                                .text_size(s.p(12.))
                                .text_color(s.ink)
                                .line_height(relative(1.45)),
                        )
                    }),
            );
        } else {
            card = card.child(
                col()
                    .flex_1()
                    .px(s.p(12.))
                    .py(s.p(9.))
                    .gap(s.p(5.))
                    .child(
                        row()
                            .gap(s.p(7.))
                            .child(s.dot(dot_color))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(s.p(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(s.ink)
                                    .child(result.label.clone()),
                            )
                            .when(!supported, |b| {
                                b.child(
                                    div()
                                        .text_size(s.p(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(s.danger)
                                        .child(self.t(state_key(result.state))),
                                )
                            }),
                    )
                    .when(!summary.is_empty(), |b| {
                        b.child(
                            self.num(summary)
                                .pl(s.p(13.))
                                .text_size(s.p(11.5))
                                .text_color(s.muted)
                                .line_height(relative(1.38)),
                        )
                    })
                    .child(row().mt_auto().pt(s.p(2.)).pl(s.p(7.)).child(actions)),
            );
        }

        card.when(expanded, |b| {
            b.child(s.hairline_h().bg(s.grid))
                .child(self.evidence(result))
        })
    }

    /// Quiet borderless compact item for unsupported / not-checked protocols.
    fn muted_protocol_item(
        &self,
        index: usize,
        result: &ProtocolDetection,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let s = self.skin;
        let expanded = self.protocol.evidence == Some(index);
        row()
            .id(("evidence", index))
            .flex_none()
            .h(s.p(26.))
            .px(s.p(8.))
            .gap(s.p(6.))
            .rounded(s.p(5.))
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .when(expanded, |b| b.bg(s.hover))
            .when(!expanded, |b| b.hover(move |b| b.bg(s.hover.opacity(0.65))))
            .focus_visible(move |b| b.bg(s.hover))
            .tooltip(shell::tip(format!(
                "{} · {}",
                result.label,
                self.t(state_key(result.state))
            )))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.protocol.evidence = (!expanded).then_some(index);
                cx.notify();
            }))
            .child(
                div()
                    .flex_none()
                    .size(s.p(4.))
                    .rounded_full()
                    .bg(if expanded {
                        s.muted
                    } else {
                        s.faint.opacity(0.6)
                    }),
            )
            .child(
                div()
                    .text_size(s.p(12.))
                    .text_color(if expanded { s.ink } else { s.muted })
                    .child(result.label.clone()),
            )
            .when(result.state == DetectionState::NotChecked, |b| {
                b.child(
                    div()
                        .text_size(s.p(10.5))
                        .text_color(s.faint)
                        .child(self.t("scanNotChecked")),
                )
            })
    }

    pub(super) fn detection_view(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let ready = self.control_ready(true);
        let mut controls = row()
            .reveal_on_tab(&self.protocol.controls_scroll)
            .gap(s.p(6.))
            .flex_wrap();
        for (full, key) in [(false, "scan"), (true, "fullScan")] {
            controls = controls.child(
                s.button(
                    key,
                    if full { "" } else { "search" },
                    self.t(key),
                    enabled(ready, if full { Kind::Plain } else { Kind::Primary }),
                )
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
                enabled(can_export, Kind::Flat),
            )
            .when(can_export, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.open_protocol_report(cx)))
            }),
        );
        // Quiet inline safety note (no heavy full-width red rectangle banner)
        let warning = row()
            .flex_none()
            .gap(s.p(6.))
            .child(s.icon("info", 13.).text_color(s.warn))
            .child(
                s.label(self.t("scanDisconnectLoad"))
                    .text_size(s.p(11.5))
                    .text_color(s.muted),
            );
        let mut content = col()
            .gap(s.p(10.))
            .flex_none()
            .child(controls)
            .child(warning);
        let pane_w = self.protocol_pane_width();
        let Some(report) = self.protocol.report.as_ref() else {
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
                                .text_size(s.p(12.))
                                .text_color(s.muted)
                                .line_height(relative(1.55))
                                .child(self.t(hint)),
                        )
                });
            let [first, second] = blocks;
            return content.child(
                div()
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

        // Calm borderless status summary strip
        let mut summary_line = row()
            .flex_none()
            .flex_wrap()
            .gap(s.p(10.))
            .pt(s.p(2.))
            .child(
                div()
                    .text_size(s.p(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(s.ink)
                    .child(self.t(status_key(report))),
            )
            .when_some(
                report.active.clone().filter(|v| !v.is_empty()),
                |b, active| b.child(s.label(active)),
            );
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
            summary_line = summary_line.child(
                div()
                    .text_size(s.p(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if verified { s.ok } else { s.danger })
                    .child(text),
            );
        }
        summary_line = summary_line.child(spacer()).child(
            self.num(format!("{:.1} s", report.elapsed_ms as f64 / 1000.))
                .text_size(s.p(11.5))
                .text_color(s.faint),
        );
        content = content.child(summary_line);

        let mut ordered: Vec<(usize, &ProtocolDetection)> =
            report.results.iter().enumerate().collect();
        ordered.sort_by_key(|(_, r)| {
            ORDER
                .iter()
                .position(|id| *id == r.id.as_str())
                .unwrap_or(ORDER.len())
        });

        let pd_item = ordered.iter().copied().find(|(_, r)| r.id == "pd");
        let active_others: Vec<(usize, &ProtocolDetection)> = ordered
            .iter()
            .copied()
            .filter(|(_, r)| {
                r.id != "pd"
                    && matches!(r.state, DetectionState::Supported | DetectionState::Failed)
            })
            .collect();
        let inactive_others: Vec<(usize, &ProtocolDetection)> = ordered
            .iter()
            .copied()
            .filter(|(_, r)| {
                r.id != "pd"
                    && matches!(
                        r.state,
                        DetectionState::Unsupported | DetectionState::NotChecked
                    )
            })
            .collect();

        // 1. Featured USB Power Delivery
        if let Some((index, result)) = pd_item {
            content = content.child(
                col()
                    .flex_none()
                    .gap(s.p(6.))
                    .child(s.section_label(self.t("triggerGroupPd")))
                    .child(self.active_protocol_card(index, result, true, cx)),
            );
        }

        // 2. Supported (and any Failed) Standard & Vendor Protocols in calm neutral grid
        if !active_others.is_empty() {
            let cols = if pane_w >= 860. {
                3
            } else if pane_w >= 460. {
                2
            } else {
                1
            };
            let supported_count = active_others
                .iter()
                .filter(|(_, r)| r.state == DetectionState::Supported)
                .count();
            let mut section = col().flex_none().gap(s.p(6.)).child(
                row()
                    .gap(s.p(6.))
                    .child(s.section_label(self.t("scanSupported")))
                    .child(
                        self.num(supported_count.to_string())
                            .text_size(s.p(11.))
                            .text_color(s.faint),
                    ),
            );
            for chunk in active_others.chunks(cols) {
                let mut line = row().w_full().items_stretch().gap(s.p(8.)).flex_none();
                for &(index, result) in chunk {
                    line = line.child(self.active_protocol_card(index, result, false, cx));
                }
                for _ in chunk.len()..cols {
                    line = line.child(div().flex_1().min_w_0());
                }
                section = section.child(line);
            }
            content = content.child(section);
        }

        // 3. Quiet borderless compact wrap for Unsupported / Not Checked protocols
        if !inactive_others.is_empty() {
            let expanded_inactive = self
                .protocol
                .evidence
                .and_then(|ev| inactive_others.iter().copied().find(|(idx, _)| *idx == ev));
            let mut wrap = row().flex_wrap().gap(s.p(4.)).flex_none();
            for &(index, result) in &inactive_others {
                wrap = wrap.child(self.muted_protocol_item(index, result, cx));
            }
            content = content.child(
                col()
                    .flex_none()
                    .mt(s.p(4.))
                    .pt(s.p(10.))
                    .border_t_1()
                    .border_color(s.grid)
                    .gap(s.p(6.))
                    .child(
                        row()
                            .gap(s.p(6.))
                            .child(
                                s.section_label(self.t("scanUnsupported"))
                                    .text_color(s.faint),
                            )
                            .child(
                                self.num(inactive_others.len().to_string())
                                    .text_size(s.p(11.))
                                    .text_color(s.faint),
                            ),
                    )
                    .child(wrap)
                    .when_some(expanded_inactive, |b, (_, result)| {
                        b.child(
                            div()
                                .rounded(s.p(6.))
                                .overflow_hidden()
                                .child(self.evidence(result)),
                        )
                    }),
            );
        }

        if !report.diagnostics.is_empty() {
            content = content
                .child(s.section_label(self.t("scanDiagnostics")))
                .child(
                    div()
                        .p(s.p(10.))
                        .rounded(s.p(6.))
                        .bg(s.plot_bg)
                        .font_family(self.mono())
                        .text_size(s.p(11.5))
                        .text_color(s.muted)
                        .child(report.diagnostics.join("\n")),
                );
        }
        content
    }
}
