//! Live, idle, and pre-load resume reconciliation on file changes.

use std::time::Instant;

use server::music::folder::is_playable_name;
use server::music::resume::{Resume, ResumeSource};
use server::paths;

use super::queue::DiskOp;
use crate::app::App;
use crate::nav::music::State;
use crate::nav::music::reading::holds;

/// Move or delete recorded before boot resume loading finishes.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum PendingResumeOp {
    Remap { from: String, to: String },
    Delete(String),
}

/// Result of applying one move or rename to a resume.
pub(super) enum RemapOutcome {
    Unchanged(Resume),
    Updated(Resume),
    Cleared,
}

/// Result of replaying pre-load move and delete operations.
pub(super) enum Replay {
    Unchanged(Resume),
    Updated(Resume),
    Cleared,
}

/// Remaps a resume track and folder source after a move.
pub(super) fn remap_resume_value(mut updated: Resume, from: &str, to: &str) -> RemapOutcome {
    let track_mapped = paths::remap_prefix(&updated.track_path, from, to);
    if let Some(next) = &track_mapped {
        if !is_playable_name(paths::name(next)) {
            return RemapOutcome::Cleared;
        }
        updated.track_path.clone_from(next);
    }
    let mut source_changed = false;
    if let ResumeSource::Folder(dir) = &updated.source {
        if let Some(next_dir) = paths::remap_prefix(dir, from, to) {
            updated.source = ResumeSource::Folder(next_dir);
            source_changed = true;
        } else if track_mapped.is_some() && !holds(dir, &updated.track_path) {
            updated.source = ResumeSource::Single;
            source_changed = true;
        }
    }
    if track_mapped.is_some() || source_changed {
        RemapOutcome::Updated(updated)
    } else {
        RemapOutcome::Unchanged(updated)
    }
}

/// Replays queued move and delete operations onto `original`.
pub(super) fn apply_ops(original: &Resume, ops: &[PendingResumeOp]) -> Replay {
    let mut current = original.clone();
    for op in ops {
        match op {
            PendingResumeOp::Remap { from, to } => match remap_resume_value(current, from, to) {
                RemapOutcome::Unchanged(kept) => current = kept,
                RemapOutcome::Updated(next) => current = next,
                RemapOutcome::Cleared => return Replay::Cleared,
            },
            PendingResumeOp::Delete(path) => {
                if paths::is_same(&current.track_path, path) || holds(path, &current.track_path) {
                    return Replay::Cleared;
                }
            }
        }
    }
    if &current == original { Replay::Unchanged(current) } else { Replay::Updated(current) }
}

impl State {
    fn push_suppressed_dead(&mut self, path: &str) {
        if !self.resume.suppressed_dead.iter().any(|dead| paths::is_same(dead, path)) {
            self.resume.suppressed_dead.push(path.to_string());
        }
    }

    fn remap_suppressed_dead(&mut self, from: &str, to: &str) {
        if !paths::is_same(from, to) {
            self.resume.suppressed_dead.retain(|dead| !paths::is_same(dead, to) && !holds(to, dead));
        }
        for dead in &mut self.resume.suppressed_dead {
            if let Some(next) = paths::remap_prefix(dead, from, to) {
                *dead = next;
            }
        }
    }

    /// Clears or suppresses resume when `path` is deleted.
    pub(in crate::nav::music) fn forget_resume_if_deleted(&mut self, app: &App, path: &str) {
        if app.music.view().is_live() {
            self.resume.sync_play_gen(app.music.play_generation());
            let live_path = app.music.live_path();
            let hits_live = live_path.as_deref().is_some_and(|live| paths::is_same(live, path) || holds(path, live));
            let hits_saved = self
                .resume
                .saved
                .as_ref()
                .is_some_and(|saved| paths::is_same(&saved.track_path, path) || holds(path, &saved.track_path));
            self.push_suppressed_dead(path);
            if hits_live || hits_saved {
                self.clear_resume(app);
            }
            return;
        }
        if self.awaiting_play.is_some() {
            self.resume.sync_play_gen(app.music.play_generation());
            self.push_suppressed_dead(path);
        }
        if !self.resume.is_loaded {
            self.resume.pending_ops.push(PendingResumeOp::Delete(path.to_string()));
            if !self.resume.loading.is_free() {
                self.resume.bump_epoch();
                self.resume.last_load_try = None;
            }
            return;
        }
        if self
            .resume
            .saved
            .as_ref()
            .is_some_and(|saved| paths::is_same(&saved.track_path, path) || holds(path, &saved.track_path))
        {
            self.clear_resume(app);
        }
    }

    fn save_remapped_resume(&mut self, app: &App, updated: Resume, cancel_start: bool) {
        if cancel_start {
            self.cancel_resume_start();
        }
        self.resume.saved = Some(updated.clone());
        self.resume.is_dirty = true;
        self.resume.pending = Some(DiskOp::Save(updated));
        self.resume.bump_epoch();
        self.resume.last_save_try = None;
        self.flush_resume_io(app, true, Instant::now());
    }

    /// Remaps or clears live and idle resume when paths move.
    pub(in crate::nav::music) fn remap_resume_if_moved(&mut self, app: &App, from: &str, to: &str) {
        if app.music.view().is_live() {
            self.remap_live_resume(app, from, to);
            return;
        }
        if self.awaiting_play.is_some() || app.music.refusal().is_some() {
            if let ResumeSource::Folder(dir) = &self.resume.active_source
                && let Some(next_dir) = paths::remap_prefix(dir, from, to)
            {
                self.resume.active_source = ResumeSource::Folder(next_dir);
            }
            self.remap_suppressed_dead(from, to);
        }
        if !self.resume.is_loaded {
            self.resume.pending_ops.push(PendingResumeOp::Remap { from: from.to_string(), to: to.to_string() });
            if !self.resume.loading.is_free() {
                self.resume.bump_epoch();
                self.resume.last_load_try = None;
            }
            return;
        }
        let Some(saved) = self.resume.saved.clone() else { return };
        match remap_resume_value(saved, from, to) {
            RemapOutcome::Unchanged(_) => {}
            RemapOutcome::Updated(updated) => self.save_remapped_resume(app, updated, true),
            RemapOutcome::Cleared => self.clear_resume(app),
        }
    }

    fn remap_live_resume(&mut self, app: &App, from: &str, to: &str) {
        let live_path = app.music.live_path();
        if let ResumeSource::Folder(dir) = &self.resume.active_source {
            if let Some(next_dir) = paths::remap_prefix(dir, from, to) {
                self.resume.active_source = ResumeSource::Folder(next_dir);
            } else if live_path.as_deref().is_some_and(|live| !holds(dir, live)) {
                self.resume.active_source = ResumeSource::Single;
            }
        }
        if let Some(prev) = self.resume.last_track.as_deref()
            && let Some(next) = paths::remap_prefix(prev, from, to)
        {
            self.resume.last_track = Some(next);
        }
        self.remap_suppressed_dead(from, to);
        if live_path.as_deref().is_some_and(|live| !is_playable_name(paths::name(live))) {
            self.clear_resume(app);
            return;
        }
        let Some(saved) = self.resume.saved.clone() else { return };
        match remap_resume_value(saved, from, to) {
            RemapOutcome::Cleared => self.clear_resume(app),
            RemapOutcome::Updated(mut updated) => {
                updated.source = self.resume.active_source.clone();
                self.save_remapped_resume(app, updated, false);
            }
            RemapOutcome::Unchanged(mut kept) if kept.source != self.resume.active_source => {
                kept.source = self.resume.active_source.clone();
                self.save_remapped_resume(app, kept, false);
            }
            RemapOutcome::Unchanged(_) => {}
        }
    }
}
