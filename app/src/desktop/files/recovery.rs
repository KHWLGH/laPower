// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::desktop::connection::Shutdown;
use crate::recording::Source;
use std::io::{Seek, SeekFrom};
use std::time::Instant;

fn folder() -> io::Result<PathBuf> {
    Ok(preferences::profile(true)?.join("recording-recovery"))
}

fn valid(name: &str) -> bool {
    name.ends_with(".partial.csv")
        || name
            .strip_suffix(".csv")
            .and_then(|s| s.rsplit_once(".partial-"))
            .is_some_and(|(prefix, n)| !prefix.is_empty() && n.parse::<u32>().is_ok_and(|n| n >= 2))
}

pub(super) fn scan() -> io::Result<Vec<PathBuf>> {
    let folder = folder()?;
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for file in std::fs::read_dir(folder)? {
        let entry = file?;
        let path = entry.path();
        if entry.file_type()?.is_file() && valid(&name(&path)) {
            if let Ok(file) = File::open(&path) {
                if fs2::FileExt::try_lock_exclusive(&file).is_ok() {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    Ok(paths)
}

fn delete(path: &Path) -> io::Result<()> {
    if path.parent() != Some(folder()?.as_path())
        || !valid(&name(path))
        || !path.symlink_metadata()?.is_file()
    {
        return Err(io::Error::other("invalid recovery path"));
    }
    let guard = File::open(path)?;
    fs2::FileExt::try_lock_exclusive(&guard)?;
    std::fs::remove_file(path)
}

struct Journal {
    path: PathBuf,
    file: File,
    written: usize,
    source: Source,
}

impl Journal {
    fn checkpoint(previous: Option<Self>, data: &Recording, rewrite: bool) -> io::Result<Self> {
        match previous {
            Some(mut journal)
                if !rewrite && journal.source == data.source && journal.written <= data.len() =>
            {
                if journal.written < data.len() {
                    journal.append(data)?;
                }
                Ok(journal)
            }
            previous => {
                // Keep the last good file until the new header and every row are durable.
                let mut next = Self::new(&folder()?, data)?;
                next.append(data)?;
                if let Some(old) = previous {
                    old.discard()?;
                }
                Ok(next)
            }
        }
    }

    fn new(folder: &Path, data: &Recording) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let prefix = chrono::Local::now()
            .format("lapower_%Y%m%d_%H%M%S_")
            .to_string();
        let tmp = tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(".partial.csv")
            .tempfile_in(folder)?;
        fs2::FileExt::try_lock_exclusive(tmp.as_file())?;
        let (mut file, path) = tmp.keep().map_err(|e| e.error)?;
        csv::header(&mut file, data, csv::RECOVERY)?;
        Ok(Self {
            path,
            file,
            written: 0,
            source: data.source.clone(),
        })
    }

    fn append(&mut self, data: &Recording) -> io::Result<()> {
        self.file.seek(SeekFrom::End(0))?;
        {
            let mut writer = BufWriter::with_capacity(256 * 1024, &mut self.file);
            csv::rows(&mut writer, data, self.written, csv::RECOVERY)?;
            writer.flush()?;
        }
        self.file.rewind()?;
        self.file.write_all(csv::patch(data).as_bytes())?;
        self.file.sync_data()?;
        self.written = data.len();
        Ok(())
    }

    fn discard(self) -> io::Result<()> {
        let Self { file, path, .. } = self;
        drop(file);
        delete(&path)
    }
}

#[derive(Default)]
pub(super) struct State {
    journal: Option<Journal>,
    last_write: Option<Instant>,
    epoch: u64,
    running: bool,
    failed: bool,
    pending: bool,
    rewrite: bool,
    finishing: Option<Shutdown>,
    active: bool,
    preserve: bool,
}

impl Files {
    pub(in crate::desktop) fn recovery_name(&self, id: usize) -> String {
        self.recoveries.get(id).map(|p| name(p)).unwrap_or_default()
    }

    pub(in crate::desktop) fn recovery_count(&self) -> usize {
        self.recoveries.len()
    }
}

impl Desktop {
    // System-initiated termination may bypass the cancellable close callback.
    // GPUI gives quit observers a bounded grace period. Retain all recovery
    // files on this path, even if there is time to commit the final rows.
    pub(in crate::desktop) fn observe_quit(cx: &Context<Self>) {
        cx.on_app_quit(|this, cx| {
            let task =
                (!this.closing && !this.backend.shutting_down.load(Ordering::Acquire)).then(|| {
                    let backend = this.backend.clone();
                    let feed = this.feed.clone();
                    let prefs = this.prefs.clone();
                    let generation = this.connection.generation;
                    let spool = std::mem::take(&mut this.files.spool);
                    cx.background_spawn(async move {
                        let drained =
                            connection::drain_capture(generation, &backend, &feed, &prefs);
                        if spool.active && !spool.failed && !spool.running {
                            let data = feed.capture.lock().unwrap().data.clone();
                            if !data.is_empty() {
                                if let Err(e) =
                                    Journal::checkpoint(spool.journal, &data, spool.rewrite)
                                {
                                    eprintln!("recovery: {e}");
                                }
                            }
                        }
                        if let Err(e) =
                            drained.and_then(|d| d.finish(&backend).map_err(|e| prefs.error(&e)))
                        {
                            eprintln!("shutdown: {e}");
                        }
                    })
                });
            async move {
                if let Some(task) = task {
                    task.await;
                }
            }
        })
        .detach();
    }

    pub(in crate::desktop) fn start_spool(&mut self) {
        self.files.spool.active = self.prefs.flag("recordingTempSpool");
        // A previous write failure left its file on disk. Resuming starts a
        // fresh journal and retries the full in-memory snapshot.
        self.files.spool.failed = false;
    }

    pub(in crate::desktop) fn preserve_recovery(&mut self, cx: &mut Context<Self>) {
        self.files.spool.preserve = true;
        self.spool(true, cx);
    }

    pub(in crate::desktop) fn spool(&mut self, force: bool, cx: &mut Context<Self>) {
        let state = &mut self.files.spool;
        if self.closing
            || self.data.is_empty()
            || state.failed
            || !self.prefs.flag("recordingTempSpool")
        {
            return;
        }
        if !state.active {
            return;
        }
        if state.running {
            state.pending |= force;
            return;
        }
        let interval = if self.prefs.rate() <= 5 {
            Duration::from_secs(3)
        } else {
            Duration::from_secs(1)
        };
        if !force && state.last_write.is_some_and(|t| t.elapsed() < interval) {
            return;
        }
        let rewrite = std::mem::take(&mut state.rewrite);
        if !rewrite
            && state
                .journal
                .as_ref()
                .is_some_and(|j| j.written == self.data.len() && j.source == self.data.source)
        {
            return;
        }
        let epoch = state.epoch;
        let existing = state.journal.take();
        let data = self.data.clone();
        state.running = true;
        state.last_write = Some(Instant::now());
        self.work_quiet(
            cx,
            move || Journal::checkpoint(existing, &data, rewrite),
            move |this, result, cx| {
                let state = &mut this.files.spool;
                state.running = false;
                match result {
                    Ok(journal) if state.epoch == epoch => state.journal = Some(journal),
                    Ok(journal) => this.remove_journal(journal, cx),
                    Err(e) => {
                        if state.epoch == epoch {
                            state.failed = true;
                            this.connection.pause_requested = this.recording;
                            this.alert(
                                this.t("spoolWriteFailed")
                                    .replace("{detail}", &e.to_string()),
                                cx,
                            );
                            if this.closing {
                                this.closing = false;
                                if this.files.spool.finishing.take().is_some() {
                                    this.connection.busy = false;
                                }
                                cx.notify();
                            } else {
                                this.run_pending(cx);
                            }
                        }
                    }
                }
                if let Some(shutdown) = this.files.spool.finishing.take() {
                    this.finish_files(shutdown, cx);
                } else if std::mem::take(&mut this.files.spool.pending) {
                    this.spool(true, cx);
                }
            },
        );
    }

    pub(in crate::desktop) fn rewrite_recovery(&mut self, cx: &mut Context<Self>) {
        if self.files.spool.journal.is_some() || self.files.spool.running {
            self.files.spool.rewrite = true;
            self.spool(true, cx);
        }
    }

    fn remove_journal(&self, journal: Journal, cx: &mut Context<Self>) {
        self.work_quiet(
            cx,
            move || journal.discard(),
            |this, result, cx| {
                if let Err(e) = result {
                    this.alert(
                        this.t("recoveryCleanupFailed")
                            .replace("{detail}", &e.to_string()),
                        cx,
                    );
                }
            },
        );
    }

    pub(in crate::desktop) fn discard_spool(&mut self, cx: &mut Context<Self>) {
        let old = std::mem::take(&mut self.files.spool);
        self.files.spool.epoch = old.epoch + 1;
        self.files.spool.running = old.running;
        if let Some(journal) = old.journal {
            self.remove_journal(journal, cx);
        }
    }

    pub(in crate::desktop) fn finish_files(&mut self, shutdown: Shutdown, cx: &mut Context<Self>) {
        let spool = &mut self.files.spool;
        if spool.running {
            spool.finishing = Some(shutdown);
            return;
        }
        // drain() joined the producer and consumer. This snapshot now includes
        // any rows received after the last periodic or pause checkpoint.
        let data =
            (spool.active && !spool.failed && !self.data.is_empty()).then(|| self.data.clone());
        let previous = spool.journal.take();
        let preserve = spool.preserve;
        let rewrite = spool.rewrite;
        let backend = self.backend.clone();
        self.work(
            cx,
            move || -> Result<(), AppError> {
                let journal = data
                    .map(|data| Journal::checkpoint(previous, &data, rewrite))
                    .transpose()
                    .map_err(|e| AppError::new("spoolWriteFailed", e.to_string()))?;
                // Leave the window usable for export on a failed write. Only
                // release the journal after the backend verifies the actual ACK.
                shutdown.finish(&backend)?;
                if let Some(journal) = journal.filter(|_| !preserve) {
                    if let Err(e) = journal.discard() {
                        eprintln!("recovery cleanup: {e}");
                    }
                }
                Ok(())
            },
            |this, result, cx| match result {
                Ok(()) => cx.quit(),
                Err(error) => {
                    this.closing = false;
                    this.connection.busy = false;
                    this.files.spool.failed = true;
                    this.alert(this.prefs.error(&error), cx);
                }
            },
        );
    }

    pub(in crate::desktop) fn recovery_options(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut body = col().gap(s.p(10.)).child(
            s.label(
                self.t("recoveryFound")
                    .replace("{count}", &self.files.recoveries.len().to_string()),
            ),
        );
        for (id, path) in self.files.recoveries.iter().enumerate() {
            let path = path.clone();
            body = body.child(
                row()
                    .gap(s.p(6.))
                    .child(div().min_w_0().truncate().child(name(&path)))
                    .child(spacer())
                    .child(
                        s.button(("restore", id), "", self.t("recover"), Kind::Primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dismiss(cx);
                                this.queue_import(
                                    Import {
                                        path: path.clone(),
                                        pd: false,
                                        recovery: true,
                                    },
                                    cx,
                                );
                            })),
                    )
                    .child(s.button(("remove", id), "delete", "", Kind::Flat).on_click(
                        cx.listener(move |this, _, _, cx| this.open(Panel::DeleteRecovery(id), cx)),
                    )),
            );
        }
        body
    }

    pub(in crate::desktop) fn delete_recovery(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(path) = self.files.recoveries.get(id).cloned() else {
            return;
        };
        let target = path.clone();
        self.work(
            cx,
            move || delete(&target),
            move |this, result, cx| match result {
                Ok(()) => this.files.recoveries.retain(|p| *p != path),
                Err(e) => this.alert(
                    this.t("recoveryCleanupFailed")
                        .replace("{detail}", &e.to_string()),
                    cx,
                ),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{csv, File, Journal, Recording};
    use crate::recording::Point;

    #[test]
    fn recovery_tail_is_synced_once_and_preserves_pause_boundaries() {
        let directory = tempfile::tempdir().unwrap();
        let mut data = Recording::default();
        let mut sample = Point {
            x: 0.,
            wall_ms: 1_700_000_000_000.,
            values: [5., -1., 5., f64::NAN, 0., 0., 0., 0.],
            interval_ms: 10.,
            segment: 1.,
            magnitude: 1.25,
        };
        data.push(sample);
        let journal = Journal::new(directory.path(), &data).unwrap();
        let journal = Journal::checkpoint(Some(journal), &data, false).unwrap();
        let path = journal.path.clone();
        let other = File::open(&path).unwrap();
        assert!(fs2::FileExt::try_lock_exclusive(&other).is_err());
        drop(other);

        sample.segment = 2.;
        sample.x = 0.01;
        sample.wall_ms += 3_000.;
        data.push(sample);
        data.markers_mut().insert(1, "tail".into());
        let journal = Journal::checkpoint(Some(journal), &data, false).unwrap();
        drop(Journal::checkpoint(Some(journal), &data, false).unwrap());
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.starts_with(b"SUM,000000000002\n"));
        let saved = csv::read(bytes.as_slice(), true).unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved.markers[&1], "tail");
        assert_eq!(saved.at(1).wall_ms, sample.wall_ms);
        assert_eq!(saved.at(1).magnitude, sample.magnitude);
        assert_eq!(saved.at(1).segment, 2.);
        assert_eq!(saved.summary.energy.wh, 0.);
    }
}
