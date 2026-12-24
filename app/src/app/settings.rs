//! Loading, applying, restarting into and saving the app's settings.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use server::config::restart::{self, Split};
use server::config::{Found, Pin, Question, Settings, Stored};
use server::lock::LockExt;
use server::platform::{Fs, Worker};
use server::state::{Note as LogNote, State};
use server::storage::VIEWS_FILE;
use server::storage::joined::Storages;
use server::views;

use super::{App, storages};
use crate::nav::Lane;
use crate::note::Note;
use crate::platform::Platform;

/// Opens NAND storages off-thread, discarding stale toggles.
#[derive(Default)]
pub(super) struct NandOpen {
    lane: Lane<(u32, Arc<Storages>)>,
    turn: u32,
    is_wanted: bool,
}

impl NandOpen {
    pub(super) fn has_result(&self) -> bool {
        self.lane.has_result()
    }

    pub(super) fn is_free(&self) -> bool {
        self.lane.is_free()
    }

    pub(super) fn is_idle(&self) -> bool {
        self.lane.is_free() && !self.is_wanted
    }

    /// Cancels any waiting NAND open before shutdown.
    pub(super) fn cancel(&mut self) {
        self.is_wanted = false;
        self.turn = self.turn.wrapping_add(1);
        self.lane.take();
    }
}

/// Serializes settings saves and coalesces runtime edits off-thread.
#[derive(Default)]
pub(super) struct Saver {
    lane: Lane<()>,
    /// A runtime edit waits behind a running save.
    has_unsaved: AtomicBool,
    views: Arc<Views>,
}

/// How the lists outside the settings are viewed.
#[derive(Default)]
struct Views {
    /// Held while the settings or the views are written.
    card: Mutex<()>,
    text: Mutex<String>,
    has_unsaved: AtomicBool,
    /// The card refused them: the next save or exit retries.
    is_refused: AtomicBool,
    /// The same of the settings.
    is_settings_refused: AtomicBool,
}

impl Views {
    /// Writes the views once they changed.
    fn save(&self, sd: &dyn Fs, state: &State) {
        if self.has_unsaved.swap(false, Ordering::AcqRel) | self.is_refused.load(Ordering::Acquire) {
            let text = self.text.locked().clone();
            let saved = state.log_err(views::write(sd, &text), |cause| LogNote::save_failed(VIEWS_FILE, cause));
            self.is_refused.store(saved.is_none(), Ordering::Release);
        }
    }

    /// Notes how a save of the settings ended; whether well.
    fn note_settings(&self, saved: io::Result<()>, state: &State) -> bool {
        let is_saved = state.log_err(saved, LogNote::settings_not_saved).is_some();
        self.is_settings_refused.store(!is_saved, Ordering::Release);
        is_saved
    }
}

impl Saver {
    pub(super) fn take(&self) {
        self.lane.take();
    }

    pub(super) fn is_free(&self) -> bool {
        self.lane.is_free()
    }

    pub(super) fn needs_tick(&self) -> bool {
        let has_unsaved = [&self.has_unsaved, &self.views.has_unsaved].iter().any(|flag| flag.load(Ordering::Acquire));
        has_unsaved && self.lane.has_result()
    }

    /// Clears queued flags; whether the card lacks a change.
    pub(super) fn take_unsaved(&self, state: &State) -> bool {
        let is_refused = self.views.is_settings_refused.load(Ordering::Acquire);
        self.has_unsaved.swap(false, Ordering::AcqRel) | state.take_unsaved() | is_refused
    }

    #[cfg(test)]
    pub(super) fn has_unsaved(&self) -> bool {
        self.has_unsaved.load(Ordering::Acquire)
    }
}

/// The state from the settings file, and how it stood.
pub(super) fn stored(plat: &dyn Platform, sd: &dyn Fs) -> (Arc<State>, Found, Option<Pin>) {
    let Stored { settings, found, set_pin, retired_nand_pins } = Settings::load(sd, plat.default_formats());
    let state = State::new(settings);
    state.recall_nand_pins(retired_nand_pins);
    (state, found, set_pin)
}

impl App {
    /// Makes missing secrets; an unreadable file is not saved over.
    pub(super) fn keep_stored(&self, found: Found, set_pin: Option<Pin>) {
        let before = self.state.settings();
        let mut settings = before;
        self.fill_secrets(&mut settings);
        // Kept for later starts: programs sending it are never counted.
        settings.retired_pin = set_pin.or(settings.retired_pin);
        self.state.set_settings(settings);
        let is_saved = match found {
            Found::Unreadable(error) => {
                self.state.log(LogNote::settings_not_read(&error));
                false
            }
            // Saving again clears the spare.
            Found::Spare => self.save(&settings),
            Found::File | Found::Nothing if set_pin.is_some() || settings != before => self.save(&settings),
            Found::File | Found::Nothing => false,
        };
        // A saved file no longer holds the PIN: told once.
        if set_pin.is_some() && is_saved {
            self.state.log(LogNote::apps_need_password());
        }
    }

    /// Makes missing secrets from the system's random numbers only.
    fn fill_secrets(&self, settings: &mut Settings) {
        let made = settings.fill_secrets(|bytes| self.plat.secret(bytes));
        self.state.log_err(made, LogNote::password_not_made);
    }

    /// Edits the settings, then schedules a coalesced save when changed.
    pub fn update_settings(&self, edit: impl FnOnce(&mut Settings)) {
        if self.state.edit_settings(edit).is_some() {
            self.queue_save();
        }
    }

    /// How the lists outside the settings were last viewed.
    pub fn read_views(&self) -> String {
        views::read(self.sd.as_ref())
    }

    /// Keeps `views` as what the card already holds.
    pub fn note_views(&self, views: String) {
        *self.saver.views.text.locked() = views;
    }

    /// Schedules a save of `views` when they changed.
    pub fn keep_views(&self, views: String) {
        if *self.saver.views.text.locked() != views {
            self.note_views(views);
            self.saver.views.has_unsaved.store(true, Ordering::Release);
            self.save_unsaved();
        }
    }

    /// Applies settings at once; a server that must restarts.
    pub fn apply(&mut self, settings: &Settings) {
        self.waiting = None;
        self.store(settings);
        let changed = self.served_settings.as_ref().is_some_and(|served| restart::needs_restart(served, settings));
        if changed && self.server.is_some() {
            self.stop(Note::SettingsChanged);
            self.next_start = None;
        }
    }

    /// Applies live edits; returns a restart not already waiting.
    pub fn apply_edited(&mut self, edited: &Settings) -> Option<Settings> {
        let Some(served) = self.served_settings.filter(|_| self.server.is_some()) else {
            self.apply(edited);
            return None;
        };
        let Split { now, restart } = restart::split(&served, edited);
        let is_asked = restart.as_ref().is_some_and(|restart| self.is_new(restart));
        self.store(&now);
        if is_asked {
            return restart;
        }
        // A restart dropped before is not planned again.
        self.waiting = self.waiting.and(restart);
        None
    }

    /// Whether `restart` brings more than is set or planned.
    fn is_new(&self, restart: &Settings) -> bool {
        restart::needs_restart(&self.wanted(&self.state.settings()), restart)
    }

    /// Opens NAND again after a change `before` was refused.
    pub fn take_back(&mut self, before: &Settings) {
        let current = self.state.settings();
        let open = restart::with_nand_back(&current, before);
        if open != current {
            self.store(&open);
            self.waiting = self.waiting.map(|waiting| restart::with_nand_back(&waiting, before));
        }
    }

    /// Restarts the server into `waiting` now.
    pub fn restart_into(&mut self, waiting: &Settings) {
        self.apply(&restart::restarted(&self.state.settings(), waiting));
    }

    /// Restarts into `waiting` once no Activity runs.
    pub fn plan_restart(&mut self, waiting: &Settings) {
        self.waiting = Some(*waiting);
        self.state.log(LogNote::server_restart_planned());
    }

    /// Drops the restart that waits, and what it would apply.
    pub fn cancel_restart(&mut self) {
        self.waiting = None;
    }

    /// Whether a restart waits for the Activities.
    pub fn restart_waits(&self) -> bool {
        self.waiting.is_some()
    }

    /// `settings` with what the waiting restart applies.
    pub fn wanted(&self, settings: &Settings) -> Settings {
        self.waiting.map_or(*settings, |waiting| restart::restarted(settings, &waiting))
    }

    /// Stores settings; what they switch takes effect.
    fn store(&mut self, settings: &Settings) {
        let mut settings = *settings;
        // Turning App password on makes its letters.
        self.fill_secrets(&mut settings);
        let before = self.state.settings();
        let (had_nand, had_debug) = (before.has_nand_access(), before.is_debug);
        let had_undo = before.undo_space.bytes();
        self.state.set_settings(settings);
        self.queue_save();
        // A smaller undo space lets its oldest entries go now.
        if settings.undo_space.bytes() < had_undo {
            crate::undo::sweep(self);
        }
        if settings.is_debug != had_debug {
            self.state.log(if had_debug { LogNote::debug_off() } else { LogNote::debug_on() });
        }
        if settings.has_nand_access() != had_nand {
            let turned = if had_nand { LogNote::nand_access_off() } else { LogNote::nand_access_on() };
            self.state.log(turned);
            // One waiting already must not open NAND again.
            if let Some(waiting) = self.waiting.as_mut().filter(|_| had_nand) {
                (waiting.is_debug, waiting.is_nand_on) = (settings.is_debug, settings.is_nand_on);
            }
            self.switch_nand(settings.has_nand_access());
        }
    }

    /// Opens NAND storages off-thread when enabled, or drops them immediately.
    fn switch_nand(&mut self, is_on: bool) {
        self.nand_open.turn = self.nand_open.turn.wrapping_add(1);
        if !is_on {
            self.nand_open.is_wanted = false;
            self.nand_open.lane.take();
            self.storages = storages(&self.plat, &self.sd, &self.state, false);
            return;
        }
        self.nand_open.is_wanted = true;
        self.pump_nand_open();
    }

    /// Harvests finished NAND opens and starts one when wanted.
    pub(super) fn pump_nand_open(&mut self) {
        if let Some((turn, opened)) = self.nand_open.lane.take()
            && turn == self.nand_open.turn
            && self.state.settings().has_nand_access()
        {
            self.storages = opened;
        }
        if !self.nand_open.is_wanted || !self.nand_open.lane.is_free() {
            return;
        }
        let (turn, plat, sd, state) = (self.nand_open.turn, self.plat.clone(), self.sd.clone(), self.state.clone());
        if self.nand_open.lane.start(self, move || (turn, storages(&plat, &sd, &state, true))) {
            self.nand_open.is_wanted = false;
            if let Some((done_turn, opened)) = self.nand_open.lane.take()
                && done_turn == self.nand_open.turn
                && self.state.settings().has_nand_access()
            {
                self.storages = opened;
            }
        }
    }

    /// Whether `question` waits; never over an unreadable file.
    pub fn is_asking(&self, question: Question) -> bool {
        !self.is_settings_unread && self.state.settings().is_waiting(question)
    }

    /// Saves synchronously during start or shutdown; false when refused.
    pub(super) fn save(&self, settings: &Settings) -> bool {
        let views = &self.saver.views;
        let _guard = views.card.locked();
        let retired = self.state.retired_nand_pins();
        let saved = settings.save_beside(retired, self.sd.as_ref(), self.plat.default_formats());
        views.note_settings(saved, &self.state)
    }

    /// Writes unsaved settings and views before exit.
    pub fn flush_settings(&mut self) {
        if self.saver.take_unsaved(&self.state) {
            self.save(&self.state.settings());
        }
        let _guard = self.saver.views.card.locked();
        self.saver.views.save(self.sd.as_ref(), &self.state);
    }

    /// Marks runtime settings dirty and starts a coalesced background save.
    fn queue_save(&self) {
        self.saver.has_unsaved.store(true, Ordering::Release);
        self.save_unsaved();
    }

    /// Saves queued edits off-thread, coalescing concurrent changes.
    pub(super) fn save_unsaved(&self) {
        self.saver.lane.take();
        if self.state.take_unsaved() {
            self.saver.has_unsaved.store(true, Ordering::Release);
        }
        let has_settings = self.saver.has_unsaved.load(Ordering::Acquire);
        let has_views = self.saver.views.has_unsaved.load(Ordering::Acquire);
        if !(has_settings || has_views) || !self.saver.lane.is_free() {
            return;
        }
        let (sd, state, views) = (self.sd.clone(), self.state.clone(), self.saver.views.clone());
        let formats = self.plat.default_formats();
        self.saver.has_unsaved.store(false, Ordering::Release);
        let started = self.saver.lane.start_as(self, Worker::Keep, move || {
            let _guard = views.card.locked();
            if has_settings || views.is_settings_refused.load(Ordering::Acquire) {
                let saved = state.settings().save_beside(state.retired_nand_pins(), sd.as_ref(), formats);
                views.note_settings(saved, &state);
            }
            views.save(sd.as_ref(), &state);
        });
        if started {
            self.saver.lane.take();
        } else if has_settings {
            self.saver.has_unsaved.store(true, Ordering::Release);
        }
    }
}
