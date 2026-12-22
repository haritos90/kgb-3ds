//! The Store's engine: workers open it, screens follow its runs.

mod opener;

use std::sync::{Arc, Mutex};

use server::lock::LockExt;
use server::store::Store;
use server::store::follow::{Follow, Phase};

use super::App;
pub use opener::StoreOpener;

/// This launch's one Store, once a worker opened it.
#[derive(Clone, Default)]
pub(super) struct StoreSlot(Arc<Mutex<Option<Arc<Store>>>>);

impl App {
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
        self.store.0.locked().as_ref().map_or_default(|store| store.runs())
    }
}
