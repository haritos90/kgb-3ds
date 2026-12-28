//! The Store: its lists, and homebrew's details, scripts and removal.

mod bounds;
pub mod catalog;
mod consent;
pub mod details;
pub mod extras;
mod fetch;
pub mod follow;
pub mod games;
mod ground;
pub mod homebrew;
pub mod later;
pub mod note;
pub mod noted;
mod order;
pub mod pattern;
pub mod place;
pub mod prose;
mod release;
pub mod removal;
mod run;
mod scratch;
pub mod script;
mod section;
pub mod shelf;
pub mod sources;
pub mod unistore;
pub mod words;

use std::io;
use std::sync::{Arc, Mutex};

use crate::failure::{Failure, Fault, Result};
use crate::install::Installer;
use crate::lock::LockExt;
use crate::platform::Fs;
use crate::state::{Announced, Note, Reach, State};
use crate::storage::STORE_FILE;
use follow::{Ending, Follow, Phase};
use note::{Noted, Notes, Origin};
pub use order::{Agreed, Order};
use removal::Removal;
use run::Run;
pub use section::{CheckState, Counts, Filter, Section, Sort, SortKey, Standing, installed};

/// The Store's work: scripts queued as installs, and their notes.
pub struct Store {
    installer: Arc<Installer>,
    fs: Arc<dyn Fs>,
    state: Arc<State>,
    notes: Arc<Notes>,
    runs: Mutex<Vec<Arc<Follow>>>,
}

impl Store {
    pub fn new(installer: Arc<Installer>, fs: Arc<dyn Fs>, state: Arc<State>, notes: Arc<Notes>) -> Store {
        Store { installer, fs, state, notes, runs: Mutex::default() }
    }

    /// Queues a signed `order` in `row`; the result follows it.
    pub fn install(&self, order: Order, row: Option<Announced>) -> Result<Arc<Follow>> {
        // `Sources::install` knows which stores are still listed.
        if order.origin.is_signed() { self.queue(order, row) } else { Err(Failure::FileChanged.into()) }
    }

    /// Queues `order`, whose store the caller has checked.
    fn queue(&self, mut order: Order, row: Option<Announced>) -> Result<Arc<Follow>> {
        order.plan.check(&order.origin)?;
        for text in [&mut order.app, &mut order.script, &mut order.version, &mut order.released] {
            *text = words::named(text);
        }
        let follow = Arc::new(Follow::new(&order));
        // Made first: whatever stops this, the run ends.
        let ending = Ending(follow.clone());
        // The run tells it if the note cannot be read.
        self.follow(&follow)?;
        let versions = order.versions(&self.noted().unwrap_or_default());
        let name = order.app.clone();
        let run = Run { order, follow: follow.clone(), notes: self.notes.clone(), ending };
        // Unqueued, the dropped run ends its follow.
        follow.wait_under(self.installer.queue_errand(&name, versions, row, Box::new(run))?);
        Ok(follow)
    }

    /// Lists `follow`, unless the same run is under way.
    fn follow(&self, follow: &Arc<Follow>) -> Result<()> {
        let mut runs = self.runs.locked();
        runs.retain(|run| !run.is_ended());
        if runs.iter().any(|run| run.is_same(follow)) {
            return Err(Failure::AlreadyRunning.into());
        }
        runs.push(follow.clone());
        Ok(())
    }

    /// Runs under way, and those ended since the last.
    pub fn runs(&self) -> Vec<Arc<Follow>> {
        self.runs.locked().clone()
    }

    /// Stops what waits of `origin`'s; what runs goes on.
    pub fn cancel_waiting(&self, origin: &Origin) {
        let runs = self.runs();
        let waiting = runs.iter().filter(|run| run.origin == *origin && run.look().phase == Phase::Waiting);
        waiting.for_each(|run| run.cancel());
    }

    /// Every run noted; reads the card.
    pub fn noted(&self) -> io::Result<Noted> {
        self.notes.read(self.fs.as_ref(), &self.state)
    }

    /// Deletes `removal`'s files; past undo only if `may_lose`.
    pub fn remove(&self, removal: &Removal, reach: Reach, may_lose: bool) -> io::Result<()> {
        let unread = |cause: &io::Error| self.state.log(Note::list_failed(STORE_FILE, Fault::of_io(cause)));
        // Another app may have placed some of them since.
        let noted = self.noted().inspect_err(unread)?;
        removal.without_others(self.fs.as_ref(), &noted).run(self.fs.as_ref(), &self.state, reach, may_lose);
        let pruned = self.notes.removed(self.fs.as_ref(), &self.state, removal);
        self.state.log_err(pruned, |cause| Note::create_failed(STORE_FILE, cause));
        Ok(())
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
