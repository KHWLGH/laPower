// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
pub(super) mod payload;
pub(super) mod sheet;

use super::*;
use crate::app_error::AppError;
use crate::video_export::{self, model::*};
use km003c::DetectionReport;
use std::path::PathBuf;

#[derive(Clone)]
enum Snapshot {
    Monitor(Recording, bool),
    Detection(DetectionReport, String),
}

#[derive(Default)]
pub(super) struct Reports {
    snapshot: Option<Snapshot>,
    options: Option<VideoOptions>,
    capability: Option<Result<(), AppError>>,
    job: Option<VideoStatus>,
    preparing: bool,
}

impl Reports {
    pub fn running(&self) -> bool {
        self.preparing || self.job.as_ref().is_some_and(|s| s.state.is_active())
    }

    pub fn close(&mut self) {
        self.snapshot = None;
    }
}

fn palette(prefs: &Preferences, theme: Theme) -> VideoPalette {
    let s = Skin::palette(prefs, theme == Theme::Dark);
    let hex = |c: Hsla| format!("#{:06x}", u32::from(c.to_rgb()) >> 8);
    VideoPalette {
        background: hex(s.bg),
        card: hex(s.panel),
        ink: hex(s.text),
        muted: hex(s.muted),
        border: hex(s.line),
        accent: hex(s.hot),
        soft: hex(s.hover),
        energy: hex(s.good),
        series: std::array::from_fn(|i| hex(s.colors[i])),
    }
}

impl Desktop {
    pub(super) fn video_options(&self) -> VideoOptions {
        serde_json::from_value::<VideoOptions>(self.prefs.values["videoExport"].clone())
            .ok()
            .filter(|o| o.validate().is_ok())
            .unwrap_or_else(|| {
                serde_json::from_value(Preferences::default().values["videoExport"].clone())
                    .expect("built-in report options")
            })
    }

    pub(super) fn open_report(&mut self, cx: &mut Context<Self>) {
        if !self.reports.running() {
            let (data, recording) = {
                let state = self.feed.capture.lock().unwrap();
                (state.data.clone(), state.recording())
            };
            if data.len() < 2 || data.last_x() <= 0. {
                self.alert(self.t("videoNoData"), cx);
                return;
            }
            self.reports.snapshot = Some(Snapshot::Monitor(data, recording));
            self.set_report_options(self.video_options(), cx);
        }
        self.open(Panel::Report, cx);
    }

    pub(super) fn open_protocol_report(&mut self, cx: &mut Context<Self>) {
        if self.files.busy || self.reports.running() {
            self.alert(self.t("protocolReportExportBusy"), cx);
            return;
        }
        let Some(report) = self.protocol.report.clone() else {
            return;
        };
        let mut o = self.video_options();
        let saved = &self.prefs.values["protocolReportExport"];
        (o.width, o.height) = RESOLUTIONS[1..]
            .iter()
            .copied()
            .find(|(w, h)| saved["width"] == *w && saved["height"] == *h)
            .unwrap_or(RESOLUTIONS[1]);
        o.theme = serde_json::from_value(saved["theme"].clone()).unwrap_or(if self.skin.dark {
            Theme::Dark
        } else {
            Theme::Light
        });
        o.report_type = ReportType::Image;
        self.reports.snapshot = Some(Snapshot::Detection(report, self.protocol.scan_meta.clone()));
        self.set_report_options(o, cx);
        self.open(Panel::ProtocolReport, cx);
    }

    fn set_report_options(&mut self, options: VideoOptions, cx: &mut Context<Self>) {
        self.reports.options = Some(options);
        self.reports.capability = None;
        if options.report_type == ReportType::Video {
            self.work(
                cx,
                move || video_export::check_encoder(options),
                move |this, result, _| {
                    if this.reports.options == Some(options) {
                        this.reports.capability = Some(result);
                    }
                },
            );
        }
        cx.notify();
    }

    fn report_row(
        &self,
        key: &'static str,
        choices: &[(&str, VideoOptions)],
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        let selected = choices
            .iter()
            .position(|(_, option)| self.reports.options == Some(*option))
            .unwrap_or_default();
        let label = self.t(choices[selected].0);
        let options = choices
            .iter()
            .map(|(name, option)| (self.t(name), *option))
            .collect::<Vec<_>>();
        row()
            .reveal_on_tab(&self.form.scroll)
            .gap(s.p(8.))
            .flex_wrap()
            .justify_between()
            .child(self.t(key))
            .child(self.select_button(key, label, true).w(s.p(236.)).on_popup(
                cx,
                move |this, anchor, cx| {
                    let labels = options.iter().map(|(name, _)| name.clone());
                    let values = options.iter().map(|(_, value)| *value).collect::<Vec<_>>();
                    this.show_menu(
                        key,
                        anchor,
                        labels,
                        Some(selected),
                        cx,
                        move |this, index, cx| {
                            this.set_report_options(values[index], cx);
                        },
                    );
                },
            ))
    }

    pub(super) fn report_options(&mut self, protocol: bool, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut form = col().gap(s.p(10.)).flex_none();
        if self.reports.preparing {
            return form.child(self.t(if protocol {
                "protocolReportSaving"
            } else {
                "videoProcessing"
            }));
        }
        if let Some(job) = self
            .reports
            .job
            .as_ref()
            .filter(|job| job.state.is_active())
        {
            let id = job.id.clone();
            return form
                .child(
                    s.heading(
                        self.t("videoGenerating")
                            .replace("{percent}", &format!("{:.0}", job.progress * 100.)),
                    ),
                )
                .when_some(job.encoder.clone(), |b, value| {
                    b.child(s.label(self.t("videoAcceleration").replace("{encoder}", &value)))
                })
                .when_some(job.fallback.clone(), |b, value| {
                    b.child(s.label(self.t("videoHardwareFallback").replace("{detail}", &value)))
                })
                .child(
                    s.button(
                        "cancel-job",
                        "",
                        self.t("videoCancelEncoding"),
                        Kind::Danger,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(e) = this.backend.video_exports.cancel(&id) {
                            this.alert(this.prefs.error(&e), cx);
                        }
                    })),
                );
        }
        let Some(o) = self.reports.options else {
            return form;
        };
        let image = o.report_type == ReportType::Image;
        let mut available = image;
        if !protocol {
            form = form.child(self.report_row(
                "reportType",
                &[
                    (
                        "reportImage",
                        VideoOptions {
                            report_type: ReportType::Image,
                            ..o
                        },
                    ),
                    (
                        "reportVideo",
                        VideoOptions {
                            report_type: ReportType::Video,
                            ..o
                        },
                    ),
                ],
                cx,
            ));
        }
        let resolutions = ["720p", "1080p", "1440p", "4K"]
            .into_iter()
            .zip(RESOLUTIONS)
            .skip(usize::from(protocol))
            .map(|(label, (width, height))| (label, VideoOptions { width, height, ..o }))
            .collect::<Vec<_>>();
        form = form
            .child(self.report_row("videoResolution", &resolutions, cx))
            .child(self.report_row(
                "videoTheme",
                &[
                    (
                        "light",
                        VideoOptions {
                            theme: Theme::Light,
                            ..o
                        },
                    ),
                    (
                        "dark",
                        VideoOptions {
                            theme: Theme::Dark,
                            ..o
                        },
                    ),
                ],
                cx,
            ));
        if protocol {
            form = form.child(s.label(self.t("protocolReportDescription")));
        } else {
            if image {
                form = form.child(self.report_row(
                    "reportImageLayout",
                    &[
                        (
                            "reportWidescreen",
                            VideoOptions {
                                image_layout: ImageLayout::Widescreen,
                                ..o
                            },
                        ),
                        (
                            "reportLongImage",
                            VideoOptions {
                                image_layout: ImageLayout::Long,
                                ..o
                            },
                        ),
                    ],
                    cx,
                ));
            } else {
                form = form
                    .child(self.report_row(
                        "videoFps",
                        &[
                            ("24", VideoOptions { fps: 24, ..o }),
                            ("30", VideoOptions { fps: 30, ..o }),
                            ("60", VideoOptions { fps: 60, ..o }),
                        ],
                        cx,
                    ))
                    .child(self.report_row(
                        "videoCodec",
                        &[
                            (
                                "H.264",
                                VideoOptions {
                                    codec: Codec::H264,
                                    ..o
                                },
                            ),
                            (
                                "H.265",
                                VideoOptions {
                                    codec: Codec::H265,
                                    ..o
                                },
                            ),
                        ],
                        cx,
                    ))
                    .child(self.report_row(
                        "videoContainer",
                        &[
                            (
                                "MP4",
                                VideoOptions {
                                    format: Format::Mp4,
                                    ..o
                                },
                            ),
                            (
                                "MOV",
                                VideoOptions {
                                    format: Format::Mov,
                                    ..o
                                },
                            ),
                        ],
                        cx,
                    ))
                    .child(self.report_row(
                        "videoEncodingMode",
                        &[
                            (
                                "videoAutomatic",
                                VideoOptions {
                                    acceleration: Acceleration::Auto,
                                    ..o
                                },
                            ),
                            (
                                "videoHardwareEncoder",
                                VideoOptions {
                                    acceleration: Acceleration::Hardware,
                                    ..o
                                },
                            ),
                            (
                                "videoSoftwareEncoder",
                                VideoOptions {
                                    acceleration: Acceleration::Software,
                                    ..o
                                },
                            ),
                        ],
                        cx,
                    ))
                    .child(self.report_row(
                        "videoQuality",
                        &[
                            (
                                "videoQualityStandard",
                                VideoOptions {
                                    quality: Quality::Standard,
                                    ..o
                                },
                            ),
                            (
                                "videoQualityHigh",
                                VideoOptions {
                                    quality: Quality::High,
                                    ..o
                                },
                            ),
                            (
                                "videoQualityUltra",
                                VideoOptions {
                                    quality: Quality::Ultra,
                                    ..o
                                },
                            ),
                        ],
                        cx,
                    ))
                    .child(
                        row()
                            .reveal_on_tab(&self.form.scroll)
                            .gap(s.p(8.))
                            .justify_between()
                            .child(self.t("videoDuration"))
                            .child(self.field(
                                "videoDuration",
                                o.duration_s.to_string(),
                                "5",
                                78.,
                                cx,
                            )),
                    );
                let hint = match &self.reports.capability {
                    Some(Ok(())) => {
                        available = true;
                        self.t("videoTargetBitrate")
                            .replace("{mbps}", &format!("{:.1}", o.bitrate() as f64 / 1e6))
                    }
                    Some(Err(error)) => self.prefs.error(error),
                    None => self.t("videoCheckingCapabilities"),
                };
                form = form.child(s.label(hint));
            }
            let mut series = row()
                .reveal_on_tab(&self.form.scroll)
                .flex_wrap()
                .gap(s.p(12.))
                .child(s.label(self.t("videoSeriesGroup")));
            for (i, key) in ["voltage", "current", "power", "temperature"]
                .into_iter()
                .enumerate()
            {
                let mut next = o;
                next.visible_series[i] = !o.visible_series[i];
                series = series.child(s.toggle(key, self.t(key), o.visible_series[i]).on_click(
                    cx.listener(move |this, _, _, cx| this.set_report_options(next, cx)),
                ));
            }
            let markers = s
                .toggle("report-markers", self.t("reportMarkers"), o.show_markers)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_report_options(
                        VideoOptions {
                            show_markers: !o.show_markers,
                            ..o
                        },
                        cx,
                    )
                }));
            let details = s
                .toggle(
                    "report-details",
                    self.t("reportMarkerDetails"),
                    o.show_marker_details,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_report_options(
                        VideoOptions {
                            show_marker_details: !o.show_marker_details,
                            ..o
                        },
                        cx,
                    )
                }));
            form = form.child(series).child(
                row()
                    .reveal_on_tab(&self.form.scroll)
                    .flex_wrap()
                    .gap(s.p(18.))
                    .child(markers)
                    .child(details),
            );
            if let Some(Snapshot::Monitor(data, _)) = &self.reports.snapshot {
                // A marker awaiting its first sample is outside the frozen report.
                let count =
                    data.markers.len() - usize::from(data.markers.contains_key(&data.len()));
                if (o.show_markers || o.show_marker_details)
                    && (!image || o.image_layout == ImageLayout::Widescreen)
                    && count > MAX_MARKERS
                {
                    form = form.child(
                        s.label(
                            self.t("reportMarkerLimit")
                                .replace("{count}", &count.to_string()),
                        ),
                    );
                }
            }
            form = form.child(s.label(self.t(if image {
                "reportImageNote"
            } else {
                "videoNote"
            })));
        }
        let start = if protocol {
            "protocolReportSave"
        } else if image {
            "reportStartImage"
        } else {
            "videoStart"
        };
        form.child(
            row().reveal_on_tab(&self.form.scroll).justify_end().child(
                s.button(
                    "report-start",
                    "arrow-export",
                    self.t(start),
                    enabled(available, Kind::Primary),
                )
                .when(available, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| this.save_report(protocol, o, cx)))
                }),
            ),
        )
    }

    fn save_report(&mut self, protocol: bool, mut options: VideoOptions, cx: &mut Context<Self>) {
        if self.reports.running() || self.files.busy || self.closing {
            return;
        }
        let ext = if options.report_type == ReportType::Image {
            "png"
        } else {
            let Some(duration) = self
                .value("videoDuration", cx)
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=MAX_DURATION_S).contains(n))
            else {
                self.alert(self.t("videoDurationInvalid"), cx);
                return;
            };
            options.duration_s = duration;
            if options.format == Format::Mp4 {
                "mp4"
            } else {
                "mov"
            }
        };
        let Some(snapshot) = self.reports.snapshot.clone() else {
            return;
        };
        if protocol {
            self.set(
                "protocolReportExport",
                json!({"theme":options.theme,"width":options.width,"height":options.height}),
                cx,
            );
        } else {
            self.set("videoExport", json!(options), cx);
        }
        self.files.busy = true;
        self.reports.preparing = true;
        let dialog = rfd::AsyncFileDialog::new()
            .set_file_name(files::filename(ext))
            .add_filter(
                self.t(if ext == "png" {
                    "reportPngFile"
                } else {
                    "videoFile"
                }),
                &[ext],
            );
        cx.spawn(async move |this, cx| {
            let selected = dialog.save_file().await;
            let _ = this.update(cx, move |this, cx| {
                if let Some(file) = selected.filter(|_| !this.closing) {
                    this.encode_report(snapshot, options, file.path().to_owned(), cx);
                } else {
                    this.reports.preparing = false;
                    this.files.busy = false;
                    this.run_pending(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn encode_report(
        &mut self,
        snapshot: Snapshot,
        options: VideoOptions,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let backend = self.backend.clone();
        let prefs = self.prefs.clone();
        let name = files::name(&path);
        self.work(
            cx,
            move || -> Result<Option<VideoStatus>, String> {
                match snapshot {
                    Snapshot::Monitor(data, recording) => {
                        let payload = payload::build(&data, recording, &prefs, options);
                        let ticket = backend
                            .video_exports
                            .remember_target(path)
                            .map_err(|e| prefs.error(&e))?;
                        video_export::start_export(ticket, payload, &backend)
                            .map(Some)
                            .map_err(|e| prefs.error(&e))
                    }
                    Snapshot::Detection(report, meta) => {
                        sheet::save(&report, meta, &prefs, &options, &path)?;
                        Ok(None)
                    }
                }
            },
            move |this, result, cx| {
                this.files.busy = false;
                this.reports.preparing = false;
                match result {
                    Err(e) => this.alert(e, cx),
                    Ok(None) => {
                        if this.panel == Some(Panel::ProtocolReport) {
                            this.dismiss(cx);
                        }
                        this.alert(this.t("protocolReportSaved").replace("{name}", &name), cx);
                    }
                    Ok(Some(status)) => this.watch_video(status, cx),
                }
                this.run_pending(cx);
            },
        );
    }

    fn watch_video(&mut self, status: VideoStatus, cx: &mut Context<Self>) {
        let id = status.id.clone();
        self.reports.job = Some(status);
        let exports = self.backend.video_exports.clone();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(125))
                .await;
            let status = exports.status(&id);
            let done = status.as_ref().map_or(true, |s| !s.state.is_active());
            if this
                .update(cx, |this, cx| {
                    if done {
                        this.reports.job = None;
                        if matches!(this.panel, Some(Panel::Report)) {
                            this.dismiss(cx);
                        }
                        let message = match status {
                            Err(e) => this.prefs.error(&e),
                            Ok(s) if s.state == VideoState::Completed => {
                                let mut text = this
                                    .t("videoExported")
                                    .replace("{name}", s.name.as_deref().unwrap_or_default());
                                if let Some(reason) = s.fallback {
                                    text.push_str(&format!(
                                        "\n{}",
                                        this.t("videoHardwareFallback")
                                            .replace("{detail}", &reason)
                                    ));
                                }
                                text
                            }
                            Ok(s) if s.state == VideoState::Cancelled => this.t("videoCancelled"),
                            Ok(s) => s
                                .error
                                .map(|e| this.prefs.error(&AppError::new(e.code, e.detail)))
                                .unwrap_or_else(|| this.t("videoGenerationFailed")),
                        };
                        this.alert(message, cx);
                    } else {
                        this.reports.job = status.ok();
                        if this.panel == Some(Panel::Report) {
                            cx.notify();
                        }
                    }
                })
                .is_err()
                || done
            {
                break;
            }
        })
        .detach();
    }
}
