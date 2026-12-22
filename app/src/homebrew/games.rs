//! The games table's own part of the checks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::config::Check;
use server::games::check::{self, KeptGames};
use server::lock::LockExt;
use server::platform::Worker;
use server::state::{Checks, Counter, Note};

use super::CheckState;
use super::run::{self, Running};
use crate::app::App;

/// The card's games table, shared with the checks' thread.
#[derive(Clone)]
pub struct Library {
    games: Arc<Counter>,
    /// The titles' facts are older than the table.
    is_new: Arc<AtomicBool>,
    needs_index: Arc<AtomicBool>,
    /// The missing index was made or failed this launch.
    was_indexed: Arc<AtomicBool>,
}

impl Library {
    pub(super) fn of(kept: &KeptGames) -> Library {
        Library {
            games: Arc::new(Counter::new(kept.games as u64)),
            is_new: Arc::default(),
            needs_index: Arc::new(AtomicBool::new(kept.needs_index)),
            was_indexed: Arc::default(),
        }
    }

    /// How many games it lists; zero without an index.
    pub fn games(&self) -> u64 {
        self.games.get()
    }

    /// Whether another table came since the last call.
    pub fn take_new(&self) -> bool {
        self.is_new.swap(false, Ordering::AcqRel)
    }

    /// Notes the kept table, indexed, of `games`.
    pub(super) fn follow(&self, games: usize, is_new: bool) {
        self.games.set(games as u64);
        let had_no_index = self.needs_index.swap(false, Ordering::AcqRel);
        self.is_new.fetch_or(is_new || had_no_index, Ordering::AcqRel);
    }
}

impl App {
    /// Checks the games table alone, by hand.
    pub fn check_games(&self) {
        if let Some(games) = Checks::of(|check| check == Check::Games) {
            self.check_by_hand(games);
        }
    }

    /// Indexes a kept games table that has no index.
    pub(super) fn index_games(&self) {
        let (homebrew, library) = (&self.homebrew, &self.homebrew.library);
        let is_waiting = library.needs_index.load(Ordering::Acquire) && !library.was_indexed.load(Ordering::Acquire);
        if !is_waiting || self.state.is_writing() || homebrew.is_running.swap(true, Ordering::AcqRel) {
            return;
        }
        library.was_indexed.store(true, Ordering::Release);
        *homebrew.games.state.locked() = CheckState::Running;
        let running = Running::of(homebrew);
        homebrew.bump();
        let (sd, state) = (self.sd.clone(), self.state.clone());
        let (library, track) = (library.clone(), homebrew.games.state.clone());
        let work = move || {
            let _running = running;
            let active = run::begin_row(&state, Check::Games, 1);
            let made = check::reindex(sd.as_ref(), &active.transfer).map(|games| library.follow(games, true));
            run::settle(&state, active, &track, made, check::failure_note);
        };
        if let Err(error) = self.plat.spawn(Worker::UpdateCheck, Box::new(work)) {
            self.state.log(Note::worker_not_started(Worker::UpdateCheck.as_str(), &error));
        }
    }
}
