//! The games table's own part of the checks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use server::config::Check;
use server::games::check::{self, KeptGames};
use server::lock::LockExt;
use server::platform::Worker;
use server::state::{Counter, Note};

use super::CheckState;
use super::run::{self, Running};
use crate::app::App;

/// Indexes made in one launch, should each go missing.
const INDEX_TRIES: u8 = 3;

/// The card's games table, shared with the checks' thread.
#[derive(Clone)]
pub struct Library {
    games: Arc<Counter>,
    /// The titles' facts are older than the table.
    is_new: Arc<AtomicBool>,
    needs_index: Arc<AtomicBool>,
    /// Indexes tried this launch; a failure spends them all.
    index_tries: Arc<AtomicU8>,
}

impl Library {
    pub(super) fn of(kept: &KeptGames) -> Library {
        Library {
            games: Arc::new(Counter::new(kept.games as u64)),
            is_new: Arc::default(),
            needs_index: Arc::new(AtomicBool::new(kept.needs_index)),
            index_tries: Arc::default(),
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

    fn may_try(&self) -> bool {
        self.index_tries.load(Ordering::Acquire) < INDEX_TRIES
    }

    /// Whether the table stays without the index it needs.
    pub fn has_given_up(&self) -> bool {
        self.needs_index.load(Ordering::Acquire) && !self.may_try()
    }

    /// Asks for an index, as a reading found none.
    pub fn want_index(&self) {
        self.needs_index.store(true, Ordering::Release);
    }

    /// Notes the kept table, indexed, of `games`.
    pub(super) fn follow(&self, games: usize, is_new: bool) {
        self.games.set(games as u64);
        let had_no_index = self.needs_index.swap(false, Ordering::AcqRel);
        self.is_new.fetch_or(is_new || had_no_index, Ordering::AcqRel);
    }
}

impl App {
    /// Indexes a kept games table that has no index.
    pub(super) fn index_games(&self) {
        let (homebrew, library) = (&self.homebrew, &self.homebrew.library);
        let is_waiting = library.needs_index.load(Ordering::Acquire) && library.may_try();
        if !is_waiting || self.state.is_writing() || homebrew.is_running.swap(true, Ordering::AcqRel) {
            return;
        }
        library.index_tries.fetch_add(1, Ordering::AcqRel);
        *homebrew.games.state.locked() = CheckState::Running;
        let running = Running::of(homebrew);
        homebrew.bump();
        let (sd, state) = (self.sd.clone(), self.state.clone());
        let (library, track) = (library.clone(), homebrew.games.state.clone());
        let work = move || {
            let _running = running;
            let active = run::begin_row(&state, Check::Games, 1);
            let made = check::reindex(sd.as_ref(), &active.transfer).map(|games| library.follow(games, true));
            if made.is_err() && !active.transfer.is_cancelled() {
                library.index_tries.store(INDEX_TRIES, Ordering::Release);
            }
            run::settle(&state, active, &track, made, check::failure_note);
        };
        if let Err(error) = self.plat.spawn(Worker::UpdateCheck, Box::new(work)) {
            self.state.log(Note::worker_not_started(Worker::UpdateCheck.as_str(), &error));
        }
    }
}
