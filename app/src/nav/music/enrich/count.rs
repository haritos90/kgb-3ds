//! One background job that counts the songs of several folders.

use std::mem;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use server::browse::{DirStatsCache, TreeWalk, WalkProgress, give_way_until_cancelled, rest_for_audio};
use server::music::folder::is_playable_name;
use server::paths;
use server::period::ENRICH_BATCH_BUDGET;
use server::platform::Fs;
use server::state::State as ServerState;

use crate::period::HIDDEN_COUNT_BUDGET;

/// Where the rows of the folders in one job stand.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::nav::music) enum Place {
    OnScreen,
    OutOfSight,
}

/// Resumable incremental tree walk held between background jobs.
pub(in crate::nav::music) struct ActiveWalk {
    pub(super) generation: u64,
    pub(super) folder: String,
    pub(super) subfolder: String,
    pub(super) walk: TreeWalk,
}

/// How far a job came with one folder.
pub(in crate::nav::music) struct Counted {
    pub(in crate::nav::music) subfolder: String,
    pub(in crate::nav::music) progress: WalkProgress,
    pub(in crate::nav::music) walk: TreeWalk,
}

/// Folders inside `folder` to count, one after the other.
pub(super) struct CountJob {
    pub(super) fs: Arc<dyn Fs>,
    pub(super) state: Arc<ServerState>,
    pub(super) dirs: Arc<DirStatsCache>,
    pub(super) audio_active: Arc<AtomicBool>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) folder: String,
    pub(super) names: Vec<String>,
    pub(super) place: Place,
    /// Goes on from the last job.
    pub(super) held: Option<ActiveWalk>,
    pub(super) epoch: u64,
}

impl CountJob {
    pub(super) fn run(&mut self) -> Vec<Counted> {
        let budget = match self.place {
            Place::OnScreen => ENRICH_BATCH_BUDGET,
            Place::OutOfSight => HIDDEN_COUNT_BUDGET,
        };
        let started = Instant::now();
        let mut counted = Vec::with_capacity(self.names.len());
        for subfolder in mem::take(&mut self.names) {
            let mut walk = self.walk_of(&subfolder);
            let progress = self.advance(&mut walk, started, budget);
            let has_ended = matches!(progress, WalkProgress::Done(_) | WalkProgress::Failed);
            counted.push(Counted { subfolder, progress, walk });
            if !has_ended || started.elapsed() >= budget {
                break;
            }
        }
        counted
    }

    fn walk_of(&mut self, subfolder: &str) -> TreeWalk {
        match self.held.take_if(|held| held.subfolder == subfolder) {
            Some(held) => held.walk,
            None => TreeWalk::new(paths::join(&self.folder, subfolder), self.epoch, is_playable_name),
        }
    }

    /// Walks on; a row on screen shows each step.
    fn advance(&self, walk: &mut TreeWalk, started: Instant, budget: Duration) -> WalkProgress {
        loop {
            let left = budget.saturating_sub(started.elapsed());
            let (fs, audio_active) = (self.fs.as_ref(), Some(self.audio_active.as_ref()));
            let progress = walk.step(fs, &self.dirs, &self.stop, audio_active, &|| self.rest(), left);
            let goes_on = matches!(progress, WalkProgress::Tick { .. }) && self.place == Place::OutOfSight;
            if !goes_on || started.elapsed() >= budget {
                return progress;
            }
        }
    }

    /// Waits before a folder is read; true to stop.
    fn rest(&self) -> bool {
        if self.place == Place::OutOfSight {
            rest_for_audio(&self.audio_active);
        }
        // Once a job elsewhere ended, `dirs` refuses the rest.
        self.pause() || self.dirs.epoch() != self.epoch
    }

    /// Waits while a file is written; true when cancelled.
    fn pause(&self) -> bool {
        give_way_until_cancelled(&self.state, &self.stop)
    }

    /// Saves once enough counts changed, unless a song plays.
    pub(super) fn save(&self) {
        let is_playing = || self.audio_active.load(Ordering::Relaxed);
        if !is_playing() && self.dirs.should_save() && !self.pause() && !is_playing() {
            self.dirs.save_quiet(self.fs.as_ref());
        }
    }
}
