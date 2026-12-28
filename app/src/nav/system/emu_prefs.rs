//! Non-blocking persistence for `/3ds/kgb/emu.ini` emulator preferences.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use server::emu::prefs::{self, PREFS_FILE, Prefs};
use server::lock::LockExt;
use server::platform::{Fs, Worker};
use server::state::{Note as LogNote, State};

use crate::app::App;
use crate::nav::Lane;

/// Shared state serialized between memory reads and background SD writes.
#[derive(Default)]
struct Inner {
    prefs: Mutex<Prefs>,
    /// Serializes SD writes on workers and shutdown.
    card: Mutex<()>,
    has_unsaved: AtomicBool,
    is_refused: AtomicBool,
}

impl Inner {
    #[optimize(size)]
    fn save_worker(&self, sd: &dyn Fs, state: &State) {
        let _guard = self.card.locked();
        while self.has_unsaved.swap(false, Ordering::AcqRel) | self.is_refused.load(Ordering::Acquire) {
            let snapshot = self.prefs.locked().clone();
            let saved = state.log_err(prefs::save(sd, &snapshot), |cause| LogNote::save_failed(PREFS_FILE, cause));
            if saved.is_some() {
                self.is_refused.store(false, Ordering::Release);
            } else {
                self.is_refused.store(true, Ordering::Release);
                break;
            }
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
        let prefs = state.log_err(prefs::load(sd), LogNote::settings_not_read).unwrap_or_default();
        EmuPrefs {
            inner: Arc::new(Inner {
                prefs: Mutex::new(prefs),
                card: Mutex::new(()),
                has_unsaved: AtomicBool::new(false),
                is_refused: AtomicBool::new(false),
            }),
            lane: Lane::default(),
        }
    }

    /// Snapshot of current emulator preferences from memory.
    pub fn current(&self) -> Prefs {
        self.inner.prefs.locked().clone()
    }

    /// Stores `prefs` in memory and queues an off-thread save.
    #[optimize(size)]
    pub fn apply(&self, app: &App, prefs: Prefs) {
        {
            let mut held = self.inner.prefs.locked();
            if *held == prefs {
                return;
            }
            *held = prefs;
        }
        self.inner.has_unsaved.store(true, Ordering::Release);
        self.pump(app);
    }

    /// Reaps finished saves and starts a worker if edits wait.
    #[optimize(size)]
    pub fn pump(&self, app: &App) {
        self.lane.take();
        let needs_save =
            self.inner.has_unsaved.load(Ordering::Acquire) || self.inner.is_refused.load(Ordering::Acquire);
        if !needs_save || !self.lane.is_free() {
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
