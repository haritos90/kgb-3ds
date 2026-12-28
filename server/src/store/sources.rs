//! Stores added by link: kept, refreshed, and their apps opened.

pub mod clash;
mod fetch;
pub mod identity;
mod list;
pub mod order;
pub mod standing;
mod work;

use std::io;
use std::sync::{Arc, Mutex};

use super::follow::Follow;
use super::unistore::{self, App, Catalogue, MOST_ENTRY_BYTES, index};
use super::words::drawn;
use super::{Order, Store};
use crate::card;
use crate::failure::{Failure, Fault, Result};
use crate::lock::LockExt;
use crate::platform::{Fs, System};
use crate::pump::Reader;
use crate::state::{Announced, Note, State, Transfer};
use crate::storage::STORES_FILE;
use identity::{StoreId, shown};
use lang::{Label, Language};
use work::Ask;

/// The most stores kept.
pub const MOST_STORES: usize = 8;

/// A store added by its address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: StoreId,
    pub link: String,
    /// Never fetched yet: known until KGB closes.
    pub is_new: bool,
    /// As the store's file words them.
    pub title: String,
    pub author: String,
    pub revision: i64,
    /// Where its revision can be asked for alone.
    pub info_link: Option<String>,
    /// Seconds since 1970 at the last good look; else zero.
    pub checked: u64,
    /// Why the last look failed; none after a good one.
    pub fault: Option<Fault>,
}

/// An added store's app, open to show and install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub store: StoreId,
    pub app: App,
}

/// The stores in memory.
#[derive(Default)]
struct Listing {
    sources: Arc<Vec<Source>>,
    /// Whether they hold the card's.
    is_read: bool,
    /// Whether the card's changed since they were written.
    is_changed: bool,
    /// Whether the check at start was queued.
    has_checked: bool,
}

/// The added stores, their files and their waiting fetches.
pub struct Sources {
    system: Arc<dyn System>,
    fs: Arc<dyn Fs>,
    state: Arc<State>,
    list: Mutex<Listing>,
    asks: Mutex<Vec<Ask>>,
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

/// Lists `source` unless it is there or finds no room.
fn join(sources: &mut Vec<Source>, source: Source) {
    if sources.len() < MOST_STORES && !sources.iter().any(|listed| listed.id == source.id) {
        sources.push(source);
    }
}

/// Puts `source` in `id`'s place, or last; none empties it.
fn put(sources: &mut Vec<Source>, id: StoreId, source: Option<Source>) {
    match (sources.iter().position(|listed| listed.id == id), source) {
        (Some(at), Some(source)) => sources[at] = source,
        (None, Some(source)) => sources.push(source),
        (Some(at), None) => drop(sources.remove(at)),
        (None, None) => {}
    }
}

/// Whether `source` draws like another store, or as KGB's own.
fn has_namesake(sources: &[Source], source: &Source, language: Language) -> bool {
    let name = drawn(&source.title);
    let sections = [Label::StripHomebrew, Label::StripGames, Label::StoreUniversalDb];
    let own = sections.into_iter().flat_map(|label| [Language::DEFAULT, language].map(|spoken| spoken.text(label)));
    let is_other = |other: &Source| other.id != source.id && drawn(&other.title) == name;
    own.chain([lang::app::NAME]).any(|own| drawn(own) == name) || sources.iter().any(is_other)
}

/// What `source` is called: its address, beside a namesake.
pub fn called(sources: &[Source], source: &Source, language: Language) -> String {
    let address = shown(&source.link);
    if !has_namesake(sources, source, language) {
        return source.title.clone();
    }
    // Only what is hidden of their links parts these.
    let is_alike = |other: &&Source| shown(&other.link) == address && has_namesake(sources, other, language);
    let before = sources.iter().take_while(|other| other.id != source.id).filter(is_alike).count();
    if before == 0 { address } else { format!("({}) {address}", before + 1) }
}

impl Sources {
    pub fn new(system: Arc<dyn System>, fs: Arc<dyn Fs>, state: Arc<State>) -> Sources {
        let (list, asks, running) = (Mutex::default(), Mutex::default(), Mutex::default());
        Sources { system, fs, state, list, asks, running, card: Mutex::default(), working: Mutex::default() }
    }

    /// The stores as last read, from memory alone.
    pub fn list(&self) -> Arc<Vec<Source>> {
        self.list.locked().sources.clone()
    }

    /// Whether the card's list was read, from memory alone.
    pub fn is_read(&self) -> bool {
        self.list.locked().is_read
    }

    /// Whether one more store may join, from memory alone.
    pub fn has_room(&self) -> bool {
        self.list().len() < MOST_STORES
    }

    /// The stores, read from the card the first time.
    pub fn load(&self) -> io::Result<Arc<Vec<Source>>> {
        let _held = self.card.locked();
        self.loaded()
    }

    /// As `load`, for a caller that holds `card`.
    fn loaded(&self) -> io::Result<Arc<Vec<Source>>> {
        let is_read = self.list.locked().is_read;
        if !is_read {
            let mut read = list::read(self.fs.as_ref(), &self.state)?.sources;
            let mut list = self.list.locked();
            // Added before the card was read.
            list.sources.iter().for_each(|source| join(&mut read, source.clone()));
            *list = Listing { sources: Arc::new(read), is_read: true, ..Listing::default() };
        }
        Ok(self.list())
    }

    /// Writes the list with `source` for `id`, then shows it.
    fn keep(&self, id: StoreId, source: Option<Source>) -> io::Result<()> {
        let mut sources = self.loaded()?.to_vec();
        put(&mut sources, id, source.clone());
        list::write(self.fs.as_ref(), &sources)?;
        self.show(id, source);
        self.list.locked().is_changed = false;
        Ok(())
    }

    /// As `keep`, in memory until `save`.
    fn show(&self, id: StoreId, source: Option<Source>) {
        let mut list = self.list.locked();
        list.is_changed |= source.as_ref().is_some_and(|source| !source.is_new);
        // Others may have joined since it was read.
        put(Arc::make_mut(&mut list.sources), id, source);
    }

    /// Writes what checks changed; unwritten, they are only asked again.
    fn save(&self) {
        let _held = self.card.locked();
        if std::mem::take(&mut self.list.locked().is_changed) {
            let written = list::write(self.fs.as_ref(), &self.list());
            self.state.log_err(written, |cause| Note::create_failed(STORES_FILE, cause));
        }
    }

    /// Takes a store off, with its files and waiting installs.
    #[optimize(size)]
    pub fn remove(&self, id: StoreId, store: &Store) -> Result<()> {
        self.forget(id);
        let _held = self.card.locked();
        // An unreadable list holds no new store back.
        let loaded = self.loaded();
        if self.list().iter().any(|source| source.id == id && source.is_new) {
            self.show(id, None);
            return Ok(());
        }
        loaded?;
        self.keep(id, None)?;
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
    #[optimize(size)]
    pub fn catalogue(&self, id: StoreId) -> Result<Catalogue> {
        let _held = self.card.locked();
        self.indexed(id)
    }

    /// As `catalogue`, for a caller that holds `card`.
    #[optimize(size)]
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
    #[optimize(size)]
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

    /// Queues a listed store's `order` in `row`.
    #[optimize(size)]
    pub fn install(&self, store: &Store, order: Order, row: Option<Announced>) -> Result<Arc<Follow>> {
        let origin = order.origin.clone();
        let is_listed = || self.list().iter().any(|source| source.id.origin() == origin);
        if !is_listed() {
            return Err(changed());
        }
        let follow = store.queue(order, row)?;
        if is_listed() {
            return Ok(follow);
        }
        // Removed in between, too early to be found waiting.
        follow.cancel();
        Err(changed())
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
