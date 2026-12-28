// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::desktop::connection::Shutdown;
use crate::recording::Source;
use std::io::{Seek, SeekFrom};
use std::sync::{Condvar, Mutex};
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
    delete_in(&folder()?, path)
}

fn delete_in(dir: &Path, path: &Path) -> io::Result<()> {
    if path.parent() != Some(dir) || !valid(&name(path)) || !path.symlink_metadata()?.is_file() {
        return Err(io::Error::other("invalid recovery path"));
    }
    let guard = File::open(path)?;
    fs2::FileExt::try_lock_exclusive(&guard)?;
    std::fs::remove_file(path)
}

pub(super) struct Journal {
    path: PathBuf,
    file: File,
    written: usize,
    source: Source,
}

impl Journal {
    pub(super) fn checkpoint(
        previous: Option<Self>,
        data: &Recording,
        rewrite: bool,
    ) -> io::Result<Self> {
        Self::checkpoint_in(&folder()?, previous, data, rewrite)
    }

    fn checkpoint_in(
        dir: &Path,
        previous: Option<Self>,
        data: &Recording,
        rewrite: bool,
    ) -> io::Result<Self> {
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
                let next = Self::new(dir, data)?;
                if let Some(old) = previous {
                    if let Err(e) = old.discard_in(dir) {
                        eprintln!("recovery cleanup: {e}");
                    }
                }
                Ok(next)
            }
        }
    }

    fn new(folder: &Path, data: &Recording) -> io::Result<Self> {
        Self::create_with(folder, data, |file| {
            {
                let mut writer = BufWriter::with_capacity(256 * 1024, &mut *file);
                csv::header(&mut writer, data, csv::RECOVERY)?;
                csv::rows(&mut writer, data, 0, csv::RECOVERY)?;
                writer.flush()?;
            }
            file.sync_all()
        })
    }

    fn create_with(
        folder: &Path,
        data: &Recording,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let prefix = chrono::Local::now()
            .format("lapower_%Y%m%d_%H%M%S_")
            .to_string();
        let mut tmp = tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(".partial.csv")
            .tempfile_in(folder)?;
        fs2::FileExt::try_lock_exclusive(tmp.as_file())?;
        if let Err(err) = write(tmp.as_file_mut()) {
            let _ = fs2::FileExt::unlock(tmp.as_file());
            return Err(err);
        }
        let (file, path) = tmp.keep().map_err(|e| e.error)?;
        Ok(Self {
            path,
            file,
            written: data.len(),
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
        self.discard_in(&folder()?)
    }

    fn discard_in(self, dir: &Path) -> io::Result<()> {
        let Self { file, path, .. } = self;
        drop(file);
        delete_in(dir, &path)
    }
}

struct InFlightState {
    quit_claimed: bool,
    finished: bool,
    epoch: u64,
    result: Option<io::Result<Journal>>,
}

struct InFlight {
    state: Mutex<InFlightState>,
    done: Condvar,
}

impl InFlight {
    fn new() -> Self {
        Self {
            state: Mutex::new(InFlightState {
                quit_claimed: false,
                finished: false,
                epoch: 0,
                result: None,
            }),
            done: Condvar::new(),
        }
    }

    fn complete(&self, epoch: u64, result: io::Result<Journal>) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.epoch = epoch;
        guard.result = Some(result);
        guard.finished = true;
        self.done.notify_all();
    }

    fn abort(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.finished = true;
        self.done.notify_all();
    }

    fn take_for_ui(&self) -> Option<io::Result<Journal>> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.quit_claimed {
            return None;
        }
        guard.result.take()
    }

    fn claim_for_quit(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.quit_claimed = true;
    }

    fn wait_for_quit(&self) -> Option<(u64, io::Result<Journal>)> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !guard.finished {
            guard = self.done.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        guard.result.take().map(|res| (guard.epoch, res))
    }
}

struct InFlightGuard(Option<Arc<InFlight>>);

impl InFlightGuard {
    fn complete(mut self, epoch: u64, result: io::Result<Journal>) {
        if let Some(inflight) = self.0.take() {
            inflight.complete(epoch, result);
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Some(inflight) = self.0.take() {
            inflight.abort();
        }
    }
}

fn finish_quit_spool(dir: Option<&Path>, spool: State, data: &Recording) {
    let mut previous = spool.journal;
    let mut failed = spool.failed;
    if let Some(inflight) = spool.in_flight {
        if let Some((completed_epoch, result)) = inflight.wait_for_quit() {
            match result {
                Ok(journal) if completed_epoch == spool.epoch => {
                    previous = Some(journal);
                }
                Ok(journal) => {
                    if let Some(dir) = dir {
                        if let Err(e) = journal.discard_in(dir) {
                            eprintln!("recovery cleanup: {e}");
                        }
                    }
                }
                Err(e) => {
                    eprintln!("recovery: {e}");
                    if completed_epoch == spool.epoch {
                        failed = true;
                    }
                }
            }
        }
    }
    if spool.active && !failed && !data.is_empty() {
        match dir {
            Some(dir) => {
                if let Err(e) = Journal::checkpoint_in(dir, previous, data, spool.rewrite) {
                    eprintln!("recovery: {e}");
                }
            }
            None => eprintln!("recovery: recovery folder unavailable"),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    journal: Option<Journal>,
    in_flight: Option<Arc<InFlight>>,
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
                    if let Some(inflight) = &spool.in_flight {
                        inflight.claim_for_quit();
                    }
                    cx.background_spawn(async move {
                        let drained =
                            connection::drain_capture(generation, &backend, &feed, &prefs);
                        let data = feed.capture.lock().unwrap().data.clone();
                        let dir = folder().ok();
                        finish_quit_spool(dir.as_deref(), spool, &data);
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

    pub(super) fn attach_spool(&mut self, journal: Journal, cx: &mut Context<Self>) {
        let state = &mut self.files.spool;
        state.active = true;
        state.failed = false;
        state.rewrite = false;
        state.last_write = Some(Instant::now());
        if let Some(old) = state.journal.replace(journal) {
            self.remove_journal(old, cx);
        }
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
        let inflight = Arc::new(InFlight::new());
        state.in_flight = Some(inflight.clone());
        state.running = true;
        state.last_write = Some(Instant::now());
        let bg = InFlightGuard(Some(inflight.clone()));
        self.work_quiet(
            cx,
            move || {
                let result = Journal::checkpoint(existing, &data, rewrite);
                bg.complete(epoch, result);
            },
            move |this, (), cx| {
                let Some(result) = inflight.take_for_ui() else {
                    return;
                };
                let state = &mut this.files.spool;
                if state
                    .in_flight
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &inflight))
                {
                    state.in_flight = None;
                }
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
        self.files.spool.in_flight = old.in_flight;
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
    use super::{
        csv, finish_quit_spool, Arc, File, InFlight, InFlightGuard, Journal, Recording, State,
    };
    use crate::recording::Point;
    use std::io::{self, Write};
    use std::sync::mpsc;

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
        let journal =
            Journal::checkpoint_in(directory.path(), Some(journal), &data, false).unwrap();
        let path = journal.path.clone();
        let other = File::open(&path).unwrap();
        assert!(fs2::FileExt::try_lock_exclusive(&other).is_err());
        drop(other);

        sample.segment = 2.;
        sample.x = 0.01;
        sample.wall_ms += 3_000.;
        data.push(sample);
        data.markers_mut().insert(1, "tail".into());
        let journal =
            Journal::checkpoint_in(directory.path(), Some(journal), &data, false).unwrap();
        drop(Journal::checkpoint_in(directory.path(), Some(journal), &data, false).unwrap());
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

    #[test]
    fn failed_journal_creation_leaves_no_partial_file_and_old_discard_error_is_nonfatal() {
        let dir = tempfile::tempdir().unwrap();
        let mut data = Recording::default();
        data.push(Point {
            x: 0.,
            wall_ms: 1_700_000_000_000.,
            values: [5., 1., 5., f64::NAN, 0., 0., 0., 0.],
            interval_ms: 10.,
            segment: 1.,
            magnitude: f64::NAN,
        });

        let failed = Journal::create_with(dir.path(), &data, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("disk full"))
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        // Normal rewrite replaces the old recovery file once the new one is durable.
        let first = Journal::new(dir.path(), &data).unwrap();
        let first_path = first.path.clone();
        data.markers_mut().insert(0, "marked".into());
        let second = Journal::checkpoint_in(dir.path(), Some(first), &data, true).unwrap();
        assert_ne!(second.path, first_path);
        assert!(!first_path.exists());
        assert!(second.path.exists());
        drop(second);

        // A failing discard of the old journal must not fail the checkpoint after `next` synced.
        let other_dir = tempfile::tempdir().unwrap();
        let old = Journal::new(other_dir.path(), &data).unwrap();
        let next = Journal::checkpoint_in(dir.path(), Some(old), &data, true).unwrap();
        assert!(next.path.exists());
        let next_path = next.path.clone();
        drop(next);
        let saved = csv::read(std::fs::read(next_path).unwrap().as_slice(), true).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved.markers[&0], "marked");
    }

    #[test]
    fn quit_waits_for_in_flight_spool_and_checkpoints_tail() {
        let dir = tempfile::tempdir().unwrap();
        let mut initial = Recording::default();
        let first = Point {
            x: 0.,
            wall_ms: 1_700_000_000_000.,
            values: [5., 1., 5., f64::NAN, 0., 0., 0., 0.],
            interval_ms: 10.,
            segment: 1.,
            magnitude: f64::NAN,
        };
        initial.push(first);
        let mut final_data = initial.clone();
        final_data.push(Point {
            x: 0.01,
            wall_ms: 1_700_000_000_010.,
            ..first
        });
        final_data.markers_mut().insert(1, "quit-tail".into());

        let inflight = Arc::new(InFlight::new());
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let bg_dir = dir.path().to_path_buf();
        let bg_guard = InFlightGuard(Some(inflight.clone()));
        let bg_data = initial.clone();
        let spool_thread = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            let result = Journal::checkpoint_in(&bg_dir, None, &bg_data, false);
            bg_guard.complete(1, result);
        });

        started_rx.recv().unwrap();
        inflight.claim_for_quit();
        let spool = State {
            in_flight: Some(inflight.clone()),
            epoch: 1,
            running: true,
            active: true,
            ..Default::default()
        };
        let quit_dir = dir.path().to_path_buf();
        let quit_thread = std::thread::spawn(move || {
            finish_quit_spool(Some(&quit_dir), spool, &final_data);
        });

        assert!(inflight.take_for_ui().is_none());
        release_tx.send(()).unwrap();
        spool_thread.join().unwrap();
        quit_thread.join().unwrap();

        let files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1);
        let bytes = std::fs::read(&files[0]).unwrap();
        assert!(bytes.starts_with(b"SUM,000000000002\n"));
        let saved = csv::read(bytes.as_slice(), true).unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved.markers[&1], "quit-tail");
    }
}
