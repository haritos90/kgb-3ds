//! Stores added by link: kept, refreshed, and their apps opened.

pub mod clash;
mod fetch;
pub mod identity;
mod list;
pub mod order;
pub mod standing;
mod work;

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};

use super::Store;
use super::follow::Follow;
use super::unistore::{self, App, Catalogue, MOST_ENTRY_BYTES, index};
use crate::card;
use crate::failure::{Failure, Fault, Result};
use crate::lock::LockExt;
use crate::platform::{Fs, System};
use crate::pump::Reader;
use crate::state::{Note, State, Transfer};
use crate::storage::STORES_FILE;
use identity::StoreId;
use work::Ask;

/// The most stores kept.
pub const MOST_STORES: usize = 8;

/// A store added by its address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: StoreId,
    pub link: String,
    /// As the store's file words them.
    pub title: String,
    pub author: String,
    pub revision: i64,
    /// Where its revision can be asked for alone.
    pub info_link: Option<String>,
    /// Seconds since 1970, when it was last asked.
    pub checked: u64,
    /// Why the last asking failed; none when it went well.
    pub fault: Option<Fault>,
}

/// An added store's app, open to show and install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub store: StoreId,
    pub app: App,
}

/// The added stores, their files and their waiting fetches.
pub struct Sources {
    system: Arc<dyn System>,
    fs: Arc<dyn Fs>,
    state: Arc<State>,
    /// As the card holds it; none before the first reading.
    list: Mutex<Option<Arc<Vec<Source>>>>,
    asks: Mutex<VecDeque<Ask>>,
    /// The store being fetched, to stop it by.
    running: Mutex<Option<(StoreId, Arc<Transfer>)>>,
    /// Held while the stores' files change or are read.
    card: Mutex<()>,
    /// Held by the one worker that fetches.
    working: Mutex<()>,
}

/// For a store or app no longer as listed.
fn changed() -> Fault {
    Failure::FileChanged.into()
}

impl Sources {
    pub fn new(system: Arc<dyn System>, fs: Arc<dyn Fs>, state: Arc<State>) -> Sources {
        let (list, asks, running) = (Mutex::default(), Mutex::default(), Mutex::default());
        Sources { system, fs, state, list, asks, running, card: Mutex::default(), working: Mutex::default() }
    }

    /// The stores as last read, from memory alone.
    pub fn list(&self) -> Arc<Vec<Source>> {
        self.list.locked().clone().unwrap_or_default()
    }

    /// The stores, read from the card the first time.
    pub fn load(&self) -> io::Result<Arc<Vec<Source>>> {
        let _held = self.card.locked();
        self.loaded()
    }

    /// As `load`, for a caller that holds `card`.
    fn loaded(&self) -> io::Result<Arc<Vec<Source>>> {
        if let Some(list) = self.list.locked().clone() {
            return Ok(list);
        }
        let read = Arc::new(list::read(self.fs.as_ref(), &self.state)?.sources);
        *self.list.locked() = Some(read.clone());
        Ok(read)
    }

    /// Writes the list, then shows it.
    fn keep(&self, sources: Vec<Source>) -> io::Result<()> {
        list::write(self.fs.as_ref(), &sources)?;
        *self.list.locked() = Some(Arc::new(sources));
        Ok(())
    }

    /// Takes a store off, with its files and waiting installs.
    pub fn remove(&self, id: StoreId, store: &Store) -> Result<()> {
        self.forget(id);
        let _held = self.card.locked();
        let mut sources = self.loaded()?.to_vec();
        sources.retain(|source| source.id != id);
        self.keep(sources)?;
        store.cancel_waiting(&id.origin());
        self.discard(id);
        Ok(())
    }

    /// Deletes a store's files, those that are there.
    fn discard(&self, id: StoreId) {
        for path in [id.file(), id.index()] {
            card::discard(self.fs.as_ref(), &path);
        }
    }

    /// A store's apps, from its index, else its file.
    pub fn catalogue(&self, id: StoreId) -> Result<Catalogue> {
        let _held = self.card.locked();
        self.indexed(id)
    }

    /// As `catalogue`, for a caller that holds `card`.
    fn indexed(&self, id: StoreId) -> Result<Catalogue> {
        let (fs, path) = (self.fs.as_ref(), id.file());
        card::put_back(fs, &path)?;
        let stamp = index::Stamp::of(fs, &path)?.ok_or_else(changed)?;
        if stamp.size > unistore::MOST_FILE_BYTES {
            return Err(changed());
        }
        if let Some(found) = index::read(fs, &id.index(), stamp)? {
            return Ok(found);
        }
        let mut file = Reader { file: fs.open(&path)?, offset: 0, remaining: stamp.size };
        // It was whole when kept: whatever fails now changed it.
        let apps = unistore::read(&mut file, None).ok().flatten().ok_or_else(changed)?;
        self.keep_index(id, stamp, &apps);
        apps.catalogue(stamp).ok_or_else(changed)
    }

    /// Writes an index; without one the next reading makes it.
    fn keep_index(&self, id: StoreId, stamp: index::Stamp, apps: &unistore::Apps) {
        let written = index::write(self.fs.as_ref(), &id.index(), stamp, apps);
        self.state.log_err(written, |cause| Note::create_failed(&id.index(), cause));
    }

    /// Opens the app in `row` of a store's catalogue.
    pub fn open(&self, id: StoreId, catalogue: &Catalogue, row: usize) -> Result<Opened> {
        let _held = self.card.locked();
        let (fs, path) = (self.fs.as_ref(), id.file());
        let (release, mark) = catalogue.releases.releases.get(row).zip(catalogue.marks.get(row)).ok_or_else(changed)?;
        if index::Stamp::of(fs, &path)? != Some(catalogue.stamp) {
            return Err(changed());
        }
        if mark.length > MOST_ENTRY_BYTES {
            let detail = Some(format!("{} KiB", mark.length >> 10));
            return Err(Fault { failure: Failure::ReplyTooLarge, detail });
        }
        let mut entry = Reader { file: fs.open(&path)?, offset: mark.at, remaining: mark.length.into() };
        let app = App::read(&mut entry, &id.origin())?;
        if app.release.name == release.name { Ok(Opened { store: id, app }) } else { Err(changed()) }
    }

    /// Queues an opened app's script while its store is listed.
    pub fn install(&self, store: &Store, opened: &Opened, at: usize) -> Result<Arc<Follow>> {
        let is_listed = || self.list().iter().any(|source| source.id == opened.store);
        let order = opened.order(at)?;
        if !is_listed() {
            return Err(changed());
        }
        let follow = store.queue(order)?;
        if is_listed() {
            return Ok(follow);
        }
        // Removed in between, too early to be found waiting.
        follow.cancel();
        Err(changed())
    }

    /// Logs a failure to write the list.
    fn log_list(&self, written: io::Result<()>) {
        self.state.log_err(written, |cause| Note::create_failed(STORES_FILE, cause));
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
