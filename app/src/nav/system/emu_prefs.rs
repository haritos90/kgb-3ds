//! Non-blocking persistence for `/3ds/kgb/emu.ini` emulator preferences.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::emu::prefs::{self, LaunchTarget, PREFS_FILE, Prefs};
use server::lock::LockExt;
use server::platform::{Fs, Worker};
use server::state::{Note as LogNote, State};

use crate::app::App;
use crate::nav::Lane;

/// In-memory preferences paired with save turn counter.
#[derive(Default)]
struct Live {
    prefs: Prefs,
    /// Odd while a background save writes to SD.
    save_turns: u32,
}

/// Shared state serialized between memory reads and background SD writes.
#[derive(Default)]
struct Inner {
    live: Mutex<Live>,
    /// Serializes SD writes on workers and shutdown.
    card: Mutex<()>,
    stamp: AtomicU32,
    has_unsaved: AtomicBool,
    is_refused: AtomicBool,
    /// In-flight off-thread jobs that may write `emu.ini`.
    active_jobs: AtomicU32,
}

impl Inner {
    #[optimize(size)]
    fn save_worker(&self, sd: &dyn Fs, state: &State) {
        let _guard = self.card.locked();
        while self.has_unsaved.swap(false, Ordering::AcqRel) | self.is_refused.load(Ordering::Acquire) {
            let snapshot = {
                let mut live = self.live.locked();
                live.save_turns = live.save_turns.wrapping_add(1);
                live.prefs.clone()
            };
            let saved = state.log_err(prefs::save(sd, &snapshot), |cause| LogNote::save_failed(PREFS_FILE, cause));
            {
                let mut live = self.live.locked();
                live.save_turns = live.save_turns.wrapping_add(1);
            }
            if saved.is_some() {
                self.is_refused.store(false, Ordering::Release);
            } else {
                self.is_refused.store(true, Ordering::Release);
                break;
            }
        }
    }
}

/// Guard marking an off-thread `emu.ini` job in flight.
pub struct WorkGuard(Arc<Inner>);

impl Drop for WorkGuard {
    fn drop(&mut self) {
        self.0.active_jobs.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Worker handle merging completed per-game writes into live prefs.
#[derive(Clone)]
pub struct EmuPrefsSync(Arc<Inner>);

impl EmuPrefsSync {
    /// Claims an in-flight job slot until the guard drops.
    pub fn begin_work(&self) -> WorkGuard {
        self.0.active_jobs.fetch_add(1, Ordering::AcqRel);
        WorkGuard(self.0.clone())
    }

    /// Current save turn counter before starting a disk update.
    pub fn save_turn(&self) -> u32 {
        self.0.live.locked().save_turns
    }

    /// Merges a saved per-game override without clobbering concurrent edits.
    #[optimize(size)]
    pub fn merge_game(
        &self,
        sd: &dyn Fs,
        state: &State,
        rom_path: &str,
        target: LaunchTarget,
        disk: &Prefs,
        turn_before: u32,
    ) {
        let needs_sync = {
            let mut live = self.0.live.locked();
            live.prefs.set_game(rom_path, target);
            live.prefs != *disk
                || live.save_turns != turn_before
                || (live.save_turns & 1) != 0
                || self.0.has_unsaved.load(Ordering::Acquire)
                || self.0.is_refused.load(Ordering::Acquire)
        };
        self.0.stamp.fetch_add(1, Ordering::AcqRel);
        if needs_sync {
            self.0.has_unsaved.store(true, Ordering::Release);
            self.0.save_worker(sd, state);
        }
    }
}

/// Emulator preferences held in memory and saved on a worker.
#[derive(Default)]
pub struct EmuPrefs {
    inner: Arc<Inner>,
    lane: Lane<()>,
}

impl EmuPrefs {
    /// Loads preferences at startup; falls back to defaults on error.
    #[optimize(size)]
    pub fn load(sd: &dyn Fs, state: &State) -> EmuPrefs {
        let prefs = state.log_err(prefs::load(sd), |cause| LogNote::read_failed(PREFS_FILE, cause)).unwrap_or_default();
        EmuPrefs {
            inner: Arc::new(Inner {
                live: Mutex::new(Live { prefs, save_turns: 0 }),
                card: Mutex::new(()),
                stamp: AtomicU32::new(0),
                has_unsaved: AtomicBool::new(false),
                is_refused: AtomicBool::new(false),
                active_jobs: AtomicU32::new(0),
            }),
            lane: Lane::default(),
        }
    }

    /// Snapshot of current emulator preferences from memory.
    pub fn current(&self) -> Prefs {
        self.inner.live.locked().prefs.clone()
    }

    /// Worker handle for merging off-thread `[games]` disk writes.
    pub fn sync_handle(&self) -> EmuPrefsSync {
        EmuPrefsSync(self.inner.clone())
    }

    /// Revision incremented whenever stored preferences change in memory.
    pub fn stamp(&self) -> u32 {
        self.inner.stamp.load(Ordering::Acquire)
    }

    /// Replaces stored preferences and queues an off-thread save.
    #[cfg(test)]
    pub fn apply(&self, app: &App, prefs: Prefs) {
        self.update(app, |held| *held = prefs);
    }

    /// Mutates live preferences under lock and queues an off-thread save.
    #[optimize(size)]
    pub fn update(&self, app: &App, edit: impl FnOnce(&mut Prefs)) {
        let changed = {
            let mut live = self.inner.live.locked();
            let before = live.prefs.clone();
            edit(&mut live.prefs);
            live.prefs != before
        };
        if !changed {
            return;
        }
        self.inner.stamp.fetch_add(1, Ordering::AcqRel);
        self.inner.has_unsaved.store(true, Ordering::Release);
        self.pump(app);
    }

    /// Reaps finished saves and starts a worker if edits wait.
    #[optimize(size)]
    pub fn pump(&self, app: &App) {
        self.lane.take();
        if !self.inner.has_unsaved.load(Ordering::Acquire) || !self.lane.is_free() {
            return;
        }
        let (inner, sd, state) = (self.inner.clone(), app.sd.clone(), app.state.clone());
        if self.lane.start_as(app, Worker::Keep, move || inner.save_worker(sd.as_ref(), &state)) {
            self.lane.take();
        }
    }

    /// Reaps any completed background save.
    pub fn settle(&self) {
        self.lane.take();
    }

    /// Whether no background save or synced job runs now.
    pub fn is_free(&self) -> bool {
        self.lane.is_free() && self.inner.active_jobs.load(Ordering::Acquire) == 0
    }

    /// Whether a queued edit waits for the next tick.
    pub fn needs_tick(&self) -> bool {
        let has_unsaved = self.inner.has_unsaved.load(Ordering::Acquire);
        has_unsaved && self.lane.has_result()
    }

    /// Writes any pending preferences during app shutdown.
    pub fn flush(&self, sd: &dyn Fs, state: &State) {
        self.inner.save_worker(sd, state);
    }
}

#[cfg(test)]
mod tests;
