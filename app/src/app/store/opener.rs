//! Opens the Store and reads its note, on a worker.

use std::io;
use std::sync::Arc;

use server::card::{aside_path, metadata};
use server::lock::LockExt;
use server::platform::Fs;
use server::signature::Key;
use server::state::{Note, State};
use server::storage::STORE_FILE;
use server::store::Store;
use server::store::note::Noted;

use super::StoreSlot;
use crate::app::installer::InstallerSlot;
use crate::platform::Platform;

/// What a worker needs to open the Store.
#[derive(Clone)]
pub struct StoreOpener {
    pub(super) slot: StoreSlot,
    pub(super) installer: InstallerSlot,
    pub(super) plat: Arc<dyn Platform>,
    pub(super) sd: Arc<dyn Fs>,
    pub(super) state: Arc<State>,
    pub(super) key: Key,
}

impl StoreOpener {
    /// The Store over the install queue; may wait.
    pub fn open(&self) -> io::Result<Arc<Store>> {
        let installer = self.installer.open(self.plat.clone(), self.sd.clone(), self.state.clone(), self.key)?;
        let made = || Arc::new(Store::new(installer, self.sd.clone(), self.state.clone(), self.slot.notes.clone()));
        Ok(self.slot.store.locked().get_or_insert_with(made).clone())
    }

    /// What the Store placed; without a note, none is opened.
    pub fn noted(&self) -> io::Result<Noted> {
        let has = |path: &str| metadata(self.sd.as_ref(), path).map(|found| found.is_some());
        // A write cut short leaves the old note set aside.
        if has(STORE_FILE)? || has(&aside_path(STORE_FILE))? { self.open()?.noted() } else { Ok(Noted::default()) }
    }

    /// Completes what the note tells of titles, without the Store.
    pub fn complete_note(&self) {
        let completed = self.slot.notes.complete(self.sd.as_ref(), self.plat.as_ref(), &self.state);
        self.state.log_err(completed, |cause| Note::create_failed(STORE_FILE, cause));
    }
}
