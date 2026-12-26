//! The Store's engine: workers open it, screens follow its runs.

mod opener;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::homebrew::schedule::Moment;
use server::lock::LockExt;
use server::platform::{Fs, Worker};
use server::state::{Note, State};
use server::storage::STORES_FILE;
use server::store::Store;
use server::store::follow::{Follow, Phase};
use server::store::note::Notes;
use server::store::sources::Sources;

use super::App;
use crate::nav::Lane;
use crate::platform::Platform;
pub use opener::StoreOpener;

/// Ticks before an unread list of stores is read again.
const READ_AGAIN: u32 = 30;

/// This launch's one Store, once a worker opened it.
#[derive(Clone, Default)]
pub(super) struct StoreSlot {
    store: Arc<Mutex<Option<Arc<Store>>>>,
    /// Its note, which needs no Store.
    notes: Arc<Notes>,
}

/// The added stores, unread; apart, so its frame is short.
pub(super) fn sources(plat: &Arc<dyn Platform>, sd: &Arc<dyn Fs>, state: &Arc<State>) -> Arc<Sources> {
    Arc::new(Sources::new(plat.clone(), sd.clone(), state.clone()))
}

/// The one worker that reads and fetches the added stores.
#[derive(Default)]
pub(super) struct StoresWork {
    lane: Lane<()>,
    /// Whether their list was read from the card.
    is_read: Arc<AtomicBool>,
    /// Ticks since the start while it is unread.
    ticks: AtomicU32,
}

impl StoresWork {
    pub fn is_running(&self) -> bool {
        self.lane.take();
        !self.lane.is_free()
    }
}

impl App {
    /// Once a second: reads, checks and fetches the added stores.
    pub(crate) fn tick_stores(&self, moment: &Moment) {
        self.stores.check_at_start(moment);
        let work = &self.stores_work;
        let is_unread = !work.is_read.load(Ordering::Acquire);
        if is_unread && !work.is_running() && work.ticks.fetch_add(1, Ordering::Relaxed).is_multiple_of(READ_AGAIN) {
            self.start_stores();
        }
        self.work_stores();
    }

    /// Fetches what waits for the added stores, unless something runs.
    pub fn work_stores(&self) {
        if self.stores.is_waiting() && !self.stores_work.is_running() {
            self.start_stores();
        }
    }

    fn start_stores(&self) {
        let work = &self.stores_work;
        // Later failures would only say the same again.
        let is_first = work.ticks.load(Ordering::Relaxed) <= 1;
        let (stores, state, is_read) = (self.stores.clone(), self.state.clone(), work.is_read.clone());
        work.lane.start_as(self, Worker::UpdateCheck, move || {
            match stores.load() {
                Ok(_) => is_read.store(true, Ordering::Release),
                Err(cause) if is_first => state.log(Note::list_failed(STORES_FILE, cause)),
                Err(_) => {}
            }
            if stores.is_waiting() {
                stores.work();
            }
        });
    }

    pub fn store_opener(&self) -> StoreOpener {
        StoreOpener {
            slot: self.store.clone(),
            installer: self.installer.clone(),
            plat: self.plat.clone(),
            sd: self.sd.clone(),
            state: self.state.clone(),
            key: self.homebrew.key(),
        }
    }

    /// The question a run waits with, unlike any other.
    pub fn asking(&self) -> Option<(usize, u32)> {
        self.store_runs().iter().find_map(|run| match run.look().phase {
            Phase::Asking(question) => Some((Arc::as_ptr(run).addr(), question.number)),
            _ => None,
        })
    }

    /// The Store's runs; none before its first use.
    pub fn store_runs(&self) -> Vec<Arc<Follow>> {
        self.store.store.locked().as_ref().map_or_default(|store| store.runs())
    }
}
