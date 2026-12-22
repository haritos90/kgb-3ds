//! The Store's engine: workers open it, screens follow its runs.

use std::io;
use std::sync::{Arc, Mutex};

use server::lock::LockExt;
use server::platform::Fs;
use server::signature::Key;
use server::state::State;
use server::store::Store;
use server::store::follow::Follow;

use super::App;
use super::installer::InstallerSlot;
use crate::platform::Platform;

/// This launch's one Store, once a worker opened it.
#[derive(Clone, Default)]
pub(super) struct StoreSlot(Arc<Mutex<Option<Arc<Store>>>>);

/// What a worker needs to open the Store.
#[derive(Clone)]
pub struct StoreOpener {
    slot: StoreSlot,
    installer: InstallerSlot,
    plat: Arc<dyn Platform>,
    sd: Arc<dyn Fs>,
    state: Arc<State>,
    key: Key,
}

impl StoreOpener {
    /// The Store over the install queue; may wait.
    pub fn open(&self) -> io::Result<Arc<Store>> {
        let installer = self.installer.open(self.plat.clone(), self.sd.clone(), self.state.clone(), self.key)?;
        let made = || Arc::new(Store::new(installer, self.sd.clone(), self.state.clone()));
        Ok(self.slot.0.locked().get_or_insert_with(made).clone())
    }
}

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

    /// The Store's runs; none before its first use.
    pub fn store_runs(&self) -> Vec<Arc<Follow>> {
        self.store.0.locked().as_ref().map_or_default(|store| store.runs())
    }
}
