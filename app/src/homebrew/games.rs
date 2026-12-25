//! The games table's own part of the checks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use server::config::Check;
use server::games::check::KeptGames;
use server::state::Counter;

use super::claim::JobCheck;
use super::tables::{Order, Work};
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

    /// Whether nothing can be found in the table yet.
    pub fn has_no_index(&self) -> bool {
        self.needs_index.load(Ordering::Acquire)
    }

    /// Whether the table stays without the index it needs.
    pub fn has_given_up(&self) -> bool {
        self.needs_index.load(Ordering::Acquire) && !self.may_try()
    }

    /// Leaves the table without an index in this launch.
    pub(super) fn give_up(&self) {
        self.index_tries.store(INDEX_TRIES, Ordering::Release);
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
        // It takes memory that a download needs too.
        if !is_waiting || self.state.is_writing() || homebrew.is_running() {
            return;
        }
        let was = homebrew.check_state(Check::Games);
        let Some(mut job) = JobCheck::claim(homebrew, Check::Games) else { return };
        job.list(&self.state, 1);
        library.index_tries.fetch_add(1, Ordering::AcqRel);
        homebrew.tables.hold(vec![Order { job, work: Work::Index { was }, shared: self.run_handles(false) }], None);
        homebrew.tables.start();
    }
}
