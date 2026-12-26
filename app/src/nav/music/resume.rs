//! Off-thread playback resume tracking, persistence, and queue restoration.

mod queue;
mod reconcile;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use server::failure::Failure;
use server::lock::LockExt;
use server::music::folder::is_playable_name;
use server::music::player::Status;
use server::music::resume::{self, Resume, ResumeSource};
use server::paths;
use server::period::{MUSIC_RESUME_SAVE, SLOW_LISTING};
use server::platform::Fs;
use server::toast::Toast;

use self::queue::{
    DiskOp, JOINER, LoadOutcome, QueueBuild, ResumeReady, ResumeWork, Resuming, SaveOutcome, build_resume_queue,
    load_verified,
};
use self::reconcile::{PendingResumeOp, Replay, apply_ops};
use super::State;
use super::collect::Launch;
use super::reading::holds;
use crate::app::App;
use crate::nav::Lane;
use crate::period::RETRY_PAUSE;

/// Tracks resumable playback state without blocking the screen thread.
#[derive(Default)]
pub(super) struct Tracker {
    saved: Option<Resume>,
    active_source: ResumeSource,
    was_live: bool,
    last_track: Option<String>,
    last_status: Status,
    last_saved_at: Option<Instant>,
    is_dirty: bool,
    is_loaded: bool,
    pending: Option<DiskOp>,
    in_flight_op: Option<(DiskOp, u32)>,
    pending_ops: Vec<PendingResumeOp>,
    suppressed_dead: Vec<String>,
    last_play_gen: u32,
    last_load_try: Option<Instant>,
    last_save_try: Option<Instant>,
    io_lock: Arc<Mutex<()>>,
    io_epoch: Arc<AtomicU32>,
    loading: Lane<(u32, LoadOutcome)>,
    saving: Lane<SaveOutcome>,
    resuming: Lane<ResumeReady>,
    next_resume: u64,
    resuming_info: Option<Resuming>,
}

impl Tracker {
    pub(super) fn saved(&self) -> Option<&Resume> {
        self.saved.as_ref()
    }

    pub(super) fn set_source(&mut self, source: ResumeSource) {
        self.active_source = source;
        self.suppressed_dead.clear();
    }

    /// Replaces the queue's source, saved or not, by `next`'s.
    pub(super) fn follow_source(&mut self, next: impl Fn(&ResumeSource) -> Option<ResumeSource>) {
        if let Some(source) = next(&self.active_source) {
            self.active_source = source;
        }
        let Some(saved) = &mut self.saved else { return };
        let Some(source) = next(&saved.source) else { return };
        saved.source = source;
        self.pending = Some(DiskOp::Save(saved.clone()));
        self.is_dirty = true;
        self.last_save_try = None;
        self.bump_epoch();
    }

    pub(super) fn is_starting(&self) -> bool {
        self.resuming_info.is_some()
    }

    pub(super) fn slow(&self) -> Option<&Resuming> {
        self.resuming_info.as_ref().filter(|info| info.is_slow)
    }

    pub(super) fn is_moving(&self) -> bool {
        self.loading.has_result() || self.saving.has_result() || self.resuming.has_result()
    }

    pub(super) fn until(&self) -> Option<Instant> {
        self.resuming_info.as_ref().filter(|info| !info.is_slow).map(|info| info.started + SLOW_LISTING)
    }

    fn bump_epoch(&self) -> u32 {
        self.io_epoch.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    fn sync_play_gen(&mut self, play_gen: u32) {
        if play_gen != self.last_play_gen {
            self.last_play_gen = play_gen;
            self.suppressed_dead.clear();
        }
    }

    fn is_suppressed(&self, path: &str) -> bool {
        !is_playable_name(paths::name(path))
            || self.suppressed_dead.iter().any(|dead| paths::is_same(dead, path) || holds(dead, path))
    }

    #[cfg(test)]
    pub(super) fn is_dirty(&self) -> bool {
        self.is_dirty
    }

    #[cfg(test)]
    pub(super) fn active_source(&self) -> &ResumeSource {
        &self.active_source
    }

    #[cfg(test)]
    pub(super) fn is_io_idle(&self) -> bool {
        self.is_loaded && self.pending.is_none() && self.loading.is_free() && self.saving.is_free()
    }

    /// Synchronously flushes pending resume state at clean shutdown.
    pub(super) fn flush_sync(&mut self, fs: &dyn Fs) {
        self.bump_epoch();
        let _guard = self.io_lock.locked();
        if !self.is_loaded && !self.pending_ops.is_empty() {
            let ops = std::mem::take(&mut self.pending_ops);
            if let Some(loaded) = resume::load(fs) {
                match apply_ops(&loaded, &ops) {
                    Replay::Unchanged(_) => {}
                    Replay::Updated(updated) => {
                        resume::save(fs, &updated).ok();
                    }
                    Replay::Cleared => {
                        resume::clear(fs).ok();
                    }
                }
            }
            self.is_loaded = true;
            return;
        }
        let wants_clear = self.pending == Some(DiskOp::Clear)
            || (matches!(&self.in_flight_op, Some((DiskOp::Clear, _))) && self.saved.is_none());
        if wants_clear {
            resume::clear(fs).ok();
            self.pending = None;
            self.is_dirty = false;
            return;
        }
        if let Some(saved) = &self.saved
            && (self.is_dirty || self.pending.is_some() || self.in_flight_op.is_some())
        {
            resume::save(fs, saved).ok();
            self.pending = None;
            self.is_dirty = false;
        }
    }
}

impl State {
    /// Captures live playback position in RAM before shutdown.
    pub fn snapshot_resume(&mut self, app: &App) {
        self.resume.sync_play_gen(app.music.play_generation());
        let view = app.music.view();
        let Some(track) =
            view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now)).filter(|_| view.is_live())
        else {
            return;
        };
        if self.resume.is_suppressed(&track.path) {
            return;
        }
        let artist = track.detail.split(JOINER).next().unwrap_or("").to_string();
        let snapshot = Resume {
            track_path: track.path.clone(),
            title: track.title.clone(),
            artist,
            elapsed_ms: view.elapsed,
            length_ms: view.length.or(track.millis),
            source: self.resume.active_source.clone(),
        };
        if self.resume.saved.as_ref() != Some(&snapshot) {
            self.resume.saved = Some(snapshot);
            self.resume.is_dirty = true;
        }
        self.resume.was_live = true;
        self.resume.is_loaded = true;
        self.resume.pending_ops.clear();
    }

    /// Clears resume in RAM and deletes SD file off-thread.
    pub(super) fn clear_resume(&mut self, app: &App) {
        self.cancel_resume_start();
        self.resume.saved = None;
        self.resume.was_live = false;
        self.resume.last_track = None;
        self.resume.last_status = Status::Stopped;
        self.resume.last_saved_at = None;
        self.resume.is_dirty = false;
        self.resume.is_loaded = true;
        self.resume.pending_ops.clear();
        self.resume.pending = Some(DiskOp::Clear);
        self.resume.bump_epoch();
        self.resume.last_save_try = None;
        self.flush_resume_io(app, true, Instant::now());
    }

    /// Schedules off-thread resume re-verification when playback is idle.
    pub(super) fn reverify_resume_if_idle(&mut self, app: &App) {
        if app.state.is_closing()
            || app.music.view().is_live()
            || self.resume.was_live
            || self.resume.is_dirty
            || self.resume.pending.is_some()
            || self.resume.in_flight_op.is_some()
            || self.resume.resuming_info.is_some()
        {
            return;
        }
        self.resume.bump_epoch();
        self.resume.saved = None;
        self.resume.is_loaded = false;
        self.resume.last_load_try = None;
    }

    /// Cancels any in-flight off-thread resume queue build.
    pub(super) fn cancel_resume_start(&mut self) {
        if let Some(info) = self.resume.resuming_info.take() {
            info.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Starts building the saved queue off-thread to resume playback.
    pub(super) fn start_resume(&mut self, app: &App, now: Instant) {
        let Some(saved) = self.resume.saved.clone() else { return };
        if app.state.is_closing() || !self.resume.resuming.is_free() {
            return;
        }
        self.cancel_collect();
        self.resume.next_resume += 1;
        let id = self.resume.next_resume;
        let cancel = Arc::new(AtomicBool::new(false));
        let folder = paths::parent(&saved.track_path).to_string();
        let music_root = if self.root.is_empty() {
            app.state.settings().music_folder.as_str().to_string()
        } else {
            self.root.clone()
        };
        let (fs, state, songs, playlists) =
            (app.sd.clone(), app.state.clone(), self.songs.clone(), self.playlists.clone());
        let audio_active = app.music.audio_active_flag();
        let stop = cancel.clone();
        let started = self.resume.resuming.start(app, move || {
            let work = ResumeWork {
                fs: fs.as_ref(),
                state: &state,
                music_root: &music_root,
                songs: &songs,
                playlists: &playlists,
                cancel: &stop,
                audio_active: Some(audio_active.as_ref()),
            };
            let queue = build_resume_queue(&work, &saved);
            ResumeReady { id, saved, queue }
        });
        if started {
            self.resume.resuming_info = Some(Resuming { id, folder, started: now, is_slow: false, cancel });
            self.poll_resume(app, now);
        }
    }

    /// Polls off-thread resume queue build and launches playback.
    pub(super) fn poll_resume(&mut self, app: &App, now: Instant) {
        if let Some(done) = self.resume.resuming.take() {
            let matches = self.resume.resuming_info.as_ref().is_some_and(|info| info.id == done.id);
            if matches {
                self.resume.resuming_info = None;
                match done.queue {
                    QueueBuild::Ready { tracks, first, source } => {
                        self.launch_tracks(
                            app,
                            tracks,
                            Launch { first, shuffle: None, source, seek_ms: done.saved.elapsed_ms },
                            now,
                        );
                    }
                    QueueBuild::Missing => {
                        self.clear_resume(app);
                        app.refusals.because(Toast::NotStarted, Failure::NotFound);
                    }
                    QueueBuild::Failed(failure) => {
                        app.refusals.because(Toast::NotStarted, failure);
                    }
                    QueueBuild::Cancelled => {}
                }
            }
        }
        if let Some(info) = &mut self.resume.resuming_info {
            info.is_slow |= now.saturating_duration_since(info.started) >= SLOW_LISTING;
        }
    }

    /// Tracks playback, loads at boot, and saves checkpoints off-thread.
    pub(super) fn keep_resume(&mut self, app: &App, is_scanned: bool, now: Instant) -> bool {
        let mut changed = self.take_resume_io();
        self.resume.sync_play_gen(app.music.play_generation());
        let view = app.music.view();
        if view.is_live() {
            if let Some(track) = view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now)) {
                self.resume.is_loaded = true;
                self.resume.pending_ops.clear();
                if !self.resume.is_suppressed(&track.path) {
                    let artist = track.detail.split(JOINER).next().unwrap_or("").to_string();
                    let snapshot = Resume {
                        track_path: track.path.clone(),
                        title: track.title.clone(),
                        artist,
                        elapsed_ms: view.elapsed,
                        length_ms: view.length.or(track.millis),
                        source: self.resume.active_source.clone(),
                    };
                    let track_changed =
                        self.resume.last_track.as_deref().is_none_or(|prev| !paths::is_same(prev, &track.path));
                    let just_paused = matches!(view.status, Status::Paused(_))
                        && !matches!(self.resume.last_status, Status::Paused(_));
                    let checkpoint_due = view.status == Status::Playing
                        && self
                            .resume
                            .last_saved_at
                            .is_some_and(|at| now.saturating_duration_since(at) >= MUSIC_RESUME_SAVE);
                    if self.resume.saved.as_ref() != Some(&snapshot) {
                        self.resume.saved = Some(snapshot.clone());
                        self.resume.is_dirty = true;
                    }
                    self.resume.was_live = true;
                    self.resume.last_track = Some(track.path.clone());
                    self.resume.last_status = view.status;
                    if track_changed || just_paused || checkpoint_due {
                        self.resume.pending = Some(DiskOp::Save(snapshot));
                        self.resume.bump_epoch();
                        self.resume.last_saved_at = Some(now);
                        self.resume.last_save_try = None;
                    }
                }
            }
        } else {
            if self.awaiting_play.is_none() {
                self.resume.suppressed_dead.clear();
            }
            if self.resume.was_live
                && !app.state.is_closing()
                && app.music.refusal().is_none()
                && self.awaiting_play.is_none()
                && self.resume.resuming_info.is_none()
            {
                self.clear_resume(app);
                changed = true;
            }
        }
        self.flush_resume_io(app, is_scanned, now);
        changed |= self.take_resume_io();
        if (!self.resume.is_loaded && self.resume.loading.is_free())
            || (self.resume.pending.is_some() && self.resume.saving.is_free())
        {
            self.flush_resume_io(app, is_scanned, now);
            changed |= self.take_resume_io();
        }
        changed
    }

    fn take_resume_io(&mut self) -> bool {
        let mut changed = false;
        if let Some(outcome) = self.resume.saving.take() {
            let done = self.resume.in_flight_op.take();
            match outcome {
                SaveOutcome::Written => {
                    if self.resume.pending.is_none() {
                        match (done.as_ref().map(|(op, _)| op), &self.resume.saved) {
                            (Some(DiskOp::Save(written)), Some(current)) if written == current => {
                                self.resume.is_dirty = false;
                            }
                            (Some(DiskOp::Clear), None) => {
                                self.resume.is_dirty = false;
                            }
                            _ => {}
                        }
                    }
                }
                SaveOutcome::Skipped => {}
                SaveOutcome::Failed => {
                    if self.resume.pending.is_none()
                        && let Some((op, epoch)) = done
                        && self.resume.io_epoch.load(Ordering::Acquire) == epoch
                    {
                        self.resume.pending = Some(op);
                    }
                }
            }
        }
        if let Some((epoch, outcome)) = self.resume.loading.take()
            && epoch == self.resume.io_epoch.load(Ordering::Acquire)
        {
            let was_loaded = self.resume.is_loaded;
            self.resume.is_loaded = true;
            self.resume.pending_ops.clear();
            if !was_loaded && !self.resume.was_live && self.resume.pending.is_none() && self.resume.saved.is_none() {
                match outcome {
                    LoadOutcome::Loaded(found) => {
                        changed |= found.is_some();
                        self.resume.saved = found;
                    }
                    LoadOutcome::Remapped(updated) => {
                        changed = true;
                        self.resume.saved = Some(updated.clone());
                        self.resume.is_dirty = true;
                        self.resume.pending = Some(DiskOp::Save(updated));
                        self.resume.bump_epoch();
                        self.resume.last_save_try = None;
                    }
                    LoadOutcome::Cleared => {}
                    LoadOutcome::NeedsClear => {
                        self.resume.pending = Some(DiskOp::Clear);
                        self.resume.bump_epoch();
                        self.resume.last_save_try = None;
                    }
                }
            }
        }
        changed
    }

    fn flush_resume_io(&mut self, app: &App, is_scanned: bool, now: Instant) {
        let can_io = is_scanned && !app.state.is_writing() && !app.state.is_closing();
        if can_io && !self.resume.is_loaded && self.resume.loading.is_free() {
            let due = self.resume.last_load_try.is_none_or(|at| now.saturating_duration_since(at) >= RETRY_PAUSE);
            if due {
                self.resume.last_load_try = Some(now);
                let expected = self.resume.io_epoch.load(Ordering::Acquire);
                let ops = self.resume.pending_ops.clone();
                let (fs, lock, epoch) = (app.sd.clone(), self.resume.io_lock.clone(), self.resume.io_epoch.clone());
                self.resume
                    .loading
                    .start(app, move || (expected, load_verified(fs.as_ref(), &lock, &epoch, expected, &ops)));
            }
        }
        if can_io && self.resume.loading.is_free() && self.resume.pending.is_some() && self.resume.saving.is_free() {
            let due = self.resume.last_save_try.is_none_or(|at| now.saturating_duration_since(at) >= RETRY_PAUSE);
            if due && let Some(op) = self.resume.pending.take() {
                self.resume.last_save_try = Some(now);
                let expected = self.resume.io_epoch.load(Ordering::Acquire);
                self.resume.in_flight_op = Some((op.clone(), expected));
                let (fs, lock, epoch) = (app.sd.clone(), self.resume.io_lock.clone(), self.resume.io_epoch.clone());
                let started = self.resume.saving.start(app, move || {
                    let _guard = lock.locked();
                    if epoch.load(Ordering::Acquire) != expected {
                        return SaveOutcome::Skipped;
                    }
                    let ok = match op {
                        DiskOp::Save(item) => resume::save(fs.as_ref(), &item).is_ok(),
                        DiskOp::Clear => resume::clear(fs.as_ref()).is_ok(),
                    };
                    if ok { SaveOutcome::Written } else { SaveOutcome::Failed }
                });
                if !started {
                    self.resume.pending = self.resume.in_flight_op.take().map(|(op, _)| op);
                }
            }
        }
    }
}
