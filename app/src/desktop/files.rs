// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
mod recovery;

use super::*;
use crate::app_error::AppError;
use crate::recording::csv;
pub(super) use crate::recording::csv::marker;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

pub(super) struct Import {
    pub path: PathBuf,
    pub pd: bool,
    pub recovery: bool,
}

struct Export {
    data: Recording,
    messages: Option<pd::Messages>,
    generation: u64,
    through: Option<u64>,
    options: csv::Options,
}

#[derive(Default)]
pub(super) struct Files {
    pub busy: bool,
    pub importing: bool,
    pub pending_import: Option<Import>,
    requested: Option<Import>,
    recoveries: Vec<PathBuf>,
    spool: recovery::State,
}

pub(super) fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub(super) fn filename(ext: &str) -> String {
    format!(
        "lapower_{}.{ext}",
        chrono::Local::now().format("%Y%m%d_%H%M%S")
    )
}

pub(super) fn stage(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<&mut File>) -> io::Result<()>,
) -> io::Result<NamedTempFile> {
    let mut tmp = NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    {
        let mut writer = BufWriter::with_capacity(1024 * 1024, tmp.as_file_mut());
        write(&mut writer)?;
        writer.flush()?;
    }
    tmp.as_file().sync_all()?;
    Ok(tmp)
}

fn ensure_extension(path: PathBuf, ext: &str) -> (PathBuf, bool) {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return (path, false);
    }
    let mut os = path.into_os_string();
    os.push(".");
    os.push(ext);
    (PathBuf::from(os), true)
}

fn commit(tmp: NamedTempFile, path: &Path, overwrite: bool) -> io::Result<()> {
    if overwrite {
        tmp.persist(path)
    } else {
        tmp.persist_noclobber(path)
    }
    .map(|_| ())
    .map_err(|e| e.error)
}

impl Desktop {
    pub(super) fn init_files(&mut self, cx: &mut Context<Self>) {
        // Only the launch document is positional. Option values such as the
        // benchmark's --output report must never become import requests.
        let document = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| {
            p.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("csv") || ext.eq_ignore_ascii_case("json")
            })
        });
        self.work(cx, recovery::scan, move |this, files, cx| {
            match files {
                Ok(paths) => {
                    this.files.recoveries = paths;
                    if !this.files.recoveries.is_empty() && document.is_none() {
                        this.open(Panel::Recovery, cx);
                    }
                }
                Err(e) => this.alert(
                    this.t("recoveryScanFailed")
                        .replace("{detail}", &e.to_string()),
                    cx,
                ),
            }
            if let Some(path) = document {
                let pd = path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
                this.page = if pd { Page::Pd } else { Page::Monitor };
                this.queue_import(
                    Import {
                        path,
                        pd,
                        recovery: false,
                    },
                    cx,
                );
            }
        });
    }

    pub(super) fn pick_import(&mut self, pd: bool, cx: &mut Context<Self>) {
        if self.files.busy || self.files.importing || self.connection.busy || self.closing {
            return;
        }
        let (label, ext) = if pd {
            ("pdFile", "json")
        } else {
            ("csvFile", "csv")
        };
        self.files.busy = true;
        let dialog = rfd::AsyncFileDialog::new().add_filter(self.t(label), &[ext]);
        cx.spawn(async move |this, cx| {
            let selected = dialog.pick_file().await;
            let _ = this.update(cx, |this, cx| {
                this.files.busy = false;
                if let Some(file) = selected {
                    this.queue_import(
                        Import {
                            path: file.path().to_owned(),
                            pd,
                            recovery: false,
                        },
                        cx,
                    );
                }
                this.run_pending(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn queue_import(&mut self, import: Import, cx: &mut Context<Self>) {
        if self.files.importing || self.files.pending_import.is_some() || self.closing {
            return;
        }
        let pd = import.pd;
        self.files.requested = Some(import);
        let replacing = if pd {
            self.pd.count() > 0
                || self
                    .backend
                    .pd_log
                    .lock()
                    .unwrap()
                    .last_seq(self.pd.generation)
                    .is_some()
        } else {
            let state = self.feed.capture.lock().unwrap();
            state.recording() || !state.data.is_empty()
        };
        if replacing {
            self.open(Panel::Import(pd), cx);
        } else {
            self.confirm_import(cx);
        }
    }

    pub(super) fn confirm_import(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.files.requested.take() else {
            return;
        };
        self.files.pending_import = Some(request);
        self.run_pending(cx);
    }

    pub(super) fn begin_import(&mut self, cx: &mut Context<Self>) {
        if self.recording
            && self
                .files
                .pending_import
                .as_ref()
                .is_some_and(|request| !request.pd)
        {
            self.toggle_record(cx);
            return;
        }
        let Some(request) = self.files.pending_import.take() else {
            return;
        };
        self.files.importing = true;
        let path = request.path;
        let display = name(&path);
        let size = path.metadata().map(|m| m.len()).unwrap_or_default() as f64 / 1048576.;
        self.alert(
            self.t("csvImporting")
                .replace("{name}", &display)
                .replace("{size}", &format!("{size:.1}")),
            cx,
        );
        if request.pd {
            self.import_pd(path, cx);
            return;
        }
        let signed = self.prefs.flag("signedCurrent");
        let restore = request.recovery.then(|| path.clone());
        let spool_enabled = request.recovery && self.prefs.flag("recordingTempSpool");
        self.work(
            cx,
            move || {
                let file = File::open(path)
                    .map_err(|e| AppError::new("csvImportFailed", e.to_string()))?;
                let data = csv::read(BufReader::with_capacity(1024 * 1024, file), signed)?;
                let journal =
                    spool_enabled.then(|| recovery::Journal::checkpoint(None, &data, false));
                Ok::<_, AppError>((data, journal))
            },
            move |this, result, cx| {
                this.files.importing = false;
                match result {
                    Ok((data, journal)) => {
                        let count = data.len();
                        this.replace_data(data, cx);
                        let mut message =
                            this.t("csvImported").replace("{count}", &count.to_string());
                        if let Some(path) = restore {
                            this.page = Page::Monitor;
                            this.set("activeView", Page::Monitor.key(), cx);
                            match journal {
                                Some(Ok(journal)) => {
                                    this.attach_spool(journal, cx);
                                    if let Some(id) =
                                        this.files.recoveries.iter().position(|p| *p == path)
                                    {
                                        this.delete_recovery(id, cx);
                                    }
                                }
                                Some(Err(e)) => {
                                    message.push('\n');
                                    message.push_str(
                                        &this
                                            .t("spoolWriteFailed")
                                            .replace("{detail}", &e.to_string()),
                                    );
                                }
                                None => {}
                            }
                        }
                        this.alert(message, cx);
                    }
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
                this.run_pending(cx);
            },
        );
    }

    fn replace_data(&mut self, data: Recording, cx: &mut Context<Self>) {
        self.discard_spool(cx);
        let previous = {
            let mut state = self.feed.capture.lock().unwrap();
            std::mem::replace(&mut state.data, data)
        };
        self.chart.clear(cx);
        self.refresh_snapshot(cx);
        cx.background_spawn(async move {
            drop(previous);
        })
        .detach();
    }

    pub(super) fn request_clear(&mut self, pd: bool, cx: &mut Context<Self>) {
        if self.files.busy || self.files.importing || self.connection.busy || self.closing {
            return;
        }
        if self.recording && (!pd || self.prefs.flag("pdFollowRecording")) {
            return;
        }
        self.open(Panel::Clear(pd), cx);
    }

    pub(super) fn clear_data(&mut self, pd: bool, cx: &mut Context<Self>) {
        if self.files.busy || self.files.importing || self.connection.busy {
            return;
        }
        let linked = self.prefs.flag("pdFollowRecording");
        if !pd || linked {
            if self.recording {
                return;
            }
            self.replace_data(Recording::default(), cx);
        }
        if pd || linked {
            self.clear_pd(cx);
        }
    }

    pub(super) fn export_data(&mut self, pd: bool, both: bool, cx: &mut Context<Self>) {
        if self.files.busy || self.files.importing || self.closing {
            return;
        }
        if (!pd && self.data.is_empty()) || ((pd || both) && self.pd.count() == 0) {
            let key = if both {
                "exportBothMissing"
            } else if pd {
                "noMessagesToExport"
            } else {
                "noDataToExport"
            };
            self.alert(self.t(key), cx);
            return;
        }
        self.dismiss(cx);
        self.files.busy = true;
        let (label, ext) = if pd {
            ("pdFile", "json")
        } else {
            ("csvFile", "csv")
        };
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter(self.t(label), &[ext])
            .set_file_name(filename(if pd { "pd.json" } else { ext }));
        let overwrite_title = self.t("exportOverwriteTitle");
        let overwrite_message = self.t("exportOverwriteMessage");
        cx.spawn(async move |this, cx| {
            let mut paths = None;
            if let Some(chosen) = dialog.save_file().await {
                let (target, renamed) = ensure_extension(chosen.path().to_owned(), ext);
                let partner = both.then(|| target.with_extension("pd.json"));
                let Ok(snapshot) = this.update(cx, |this, _| this.export_snapshot(pd || both))
                else {
                    return;
                };
                let existing: Vec<_> = std::iter::once(&target)
                    .chain(partner.iter())
                    .filter(|p| p.exists())
                    .cloned()
                    .collect();
                let confirmed = existing.is_empty() || (!both && !renamed) || {
                    let names = existing
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let result = rfd::AsyncMessageDialog::new()
                        .set_title(overwrite_title)
                        .set_description(format!("{overwrite_message}\n\n{names}"))
                        .set_buttons(rfd::MessageButtons::OkCancel)
                        .show()
                        .await;
                    result == rfd::MessageDialogResult::Ok
                };
                if confirmed {
                    paths = Some((target, partner, existing, snapshot));
                }
            }
            let _ = this.update(cx, |this, cx| {
                if let Some((target, partner, existing, snapshot)) = paths {
                    this.write_export(snapshot, target, partner, existing, cx);
                } else {
                    this.files.busy = false;
                    this.run_pending(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn export_snapshot(&self, include_pd: bool) -> Export {
        // Capture both high-water marks before the overwrite prompt. The
        // worker can recover pending PD rows through the same fixed horizon.
        let generation = self.pd.generation;
        let (data, through) = {
            let capture = self.feed.capture.lock().unwrap();
            let through = if include_pd {
                self.backend.pd_log.lock().unwrap().last_seq(generation)
            } else {
                None
            };
            (capture.data.clone(), through)
        };
        let messages = include_pd.then(|| self.pd.log.clone());
        let opt = &self.prefs.values["csvExportOptions"];
        let options = csv::Options {
            temperature: opt["withTemp"] == true,
            source: opt["withDeviceInfo"] == true,
            markers: opt["withMarkers"] == true,
            recovery: false,
        };
        Export {
            data,
            messages,
            generation,
            through,
            options,
        }
    }

    fn write_export(
        &mut self,
        snapshot: Export,
        target: PathBuf,
        partner: Option<PathBuf>,
        existing: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Export {
            data,
            mut messages,
            generation,
            through,
            options,
        } = snapshot;
        let source = self.backend.pd_log.clone();
        let pd = messages.is_some() && partner.is_none();
        let mut names = name(&target);
        if let Some(other) = &partner {
            names.push_str(&format!(" + {}", name(other)));
        }
        let progress = if partner.is_some() {
            self.t("exportBothProgress")
        } else if pd {
            self.t("pdExportTitle")
        } else {
            self.t("csvExporting")
                .replace("{count}", &data.len().to_string())
        };
        let first_saved = self.t("csvExported").replace("{name}", &name(&target));
        self.alert(progress, cx);
        self.work(
            cx,
            move || -> io::Result<()> {
                if let Some(log) = &mut messages {
                    log.complete(&source, generation, through)?;
                }
                let first = stage(&target, |out| {
                    if pd {
                        messages.as_ref().unwrap().write(out)
                    } else {
                        csv::header(out, &data, options)?;
                        csv::rows(out, &data, 0, options)
                    }
                })?;
                let second = if let Some(other) = &partner {
                    Some(stage(other, |out| messages.as_ref().unwrap().write(out))?)
                } else {
                    None
                };
                commit(first, &target, existing.contains(&target))?;
                if let (Some(path), Some(tmp)) = (partner, second) {
                    commit(tmp, &path, existing.contains(&path)).map_err(|e| {
                        io::Error::other(format!("{first_saved}\n{}: {e}", path.display()))
                    })?;
                }
                Ok(())
            },
            move |this, result, cx| {
                this.files.busy = false;
                match result {
                    Ok(()) => this.alert(this.t("csvExported").replace("{name}", &names), cx),
                    Err(e) => this.alert(
                        this.t("exportFileFailed")
                            .replace("{name}", &names)
                            .replace("{detail}", &e.to_string()),
                        cx,
                    ),
                }
                this.run_pending(cx);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{commit, ensure_extension, stage};
    use std::io::{self, Write};
    use std::path::PathBuf;

    #[test]
    fn ensure_extension_preserves_dots_in_filename() {
        let (path, renamed) = ensure_extension(PathBuf::from("charger_20.0V"), "csv");
        assert!(renamed);
        assert_eq!(path, PathBuf::from("charger_20.0V.csv"));
        assert_eq!(
            path.with_extension("pd.json"),
            PathBuf::from("charger_20.0V.pd.json")
        );

        let (path, renamed) = ensure_extension(PathBuf::from("PD3.1_test"), "json");
        assert!(renamed);
        assert_eq!(path, PathBuf::from("PD3.1_test.json"));

        let (path, renamed) = ensure_extension(PathBuf::from("report.CSV"), "csv");
        assert!(!renamed);
        assert_eq!(path, PathBuf::from("report.CSV"));
    }

    #[test]
    fn failed_writes_and_unconfirmed_replacements_preserve_the_destination() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("记录.csv");
        std::fs::write(&path, b"saved").unwrap();
        let failed = stage(&path, |out| {
            out.write_all(b"partial")?;
            Err(io::Error::other("write failed"))
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"saved");
        let tmp = stage(&path, |out| out.write_all(b"replacement")).unwrap();
        assert_eq!(
            commit(tmp, &path, false).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"saved");
        let tmp = stage(&path, |out| out.write_all(b"replacement")).unwrap();
        commit(tmp, &path, true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
}
