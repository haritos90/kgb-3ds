//! The title list and installs that track it.

use std::io;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use server::lock::LockExt;
use server::platform::{Fs, InstallSink, Media, Power, Threads, Title, Worker};
use server::state::{Note, State};
use server::storage::joined::Storages;
use server::titles::listing::Listing;

use super::{Notes, Pending, Plat, am};
use crate::platform::{HomeHold, UpdateStage};

/// What the titles' reader needs, set at the start.
pub(super) struct Feed {
    plat: Weak<Plat>,
    state: Weak<State>,
    /// Holds install dates and kept readings; NAND closes with access.
    storages: Weak<Storages>,
}

/// Lists the installed title again however the install ends.
pub(super) struct Tracked {
    pub(super) inner: Option<Box<dyn InstallSink>>,
    pub(super) listing: Arc<Listing>,
    pub(super) names: Arc<am::Names>,
    /// The title a package installs; none for a ticket.
    pub(super) title: Option<(u64, Media)>,
    /// Starts a reader for the new title.
    pub(super) plat: Weak<Plat>,
    /// Set when the running app is being replaced.
    pub(super) restart: Option<Restart>,
    /// HOME can crash the console mid-install.
    pub(super) _home: HomeHold<'static>,
}

/// What a finished update of the running app sets off.
pub(super) struct Restart {
    pub(super) power: Pending,
    pub(super) notes: Notes,
    pub(super) stage: Arc<SharedStage>,
}

/// An update stage that threads share.
#[derive(Default)]
pub(super) struct SharedStage(AtomicU8);

impl SharedStage {
    fn load(&self) -> UpdateStage {
        let raw = self.0.load(Ordering::Acquire);
        UpdateStage::ALL.into_iter().find(|stage| *stage as u8 == raw).unwrap_or(UpdateStage::Idle)
    }

    pub(super) fn store(&self, stage: UpdateStage) {
        self.0.store(stage as u8, Ordering::Release);
    }
}

impl InstallSink for Tracked {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.inner.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write(buffer)
    }

    fn finish(mut self: Box<Self>) -> io::Result<()> {
        self.inner.take().ok_or(io::ErrorKind::BrokenPipe)?.finish()?;
        if let Some(restart) = self.restart.take() {
            restart.stage.store(UpdateStage::Updated);
            restart.notes.locked().push(Note::update_restarting());
            *restart.power.locked() = Some(Power::Restart);
        }
        Ok(())
    }

    fn cancel(mut self: Box<Self>) {
        if let Some(inner) = self.inner.take() {
            inner.cancel();
        }
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        drop(self.inner.take());
        // Still set: the update failed or was cancelled.
        if let Some(restart) = self.restart.take() {
            restart.stage.store(UpdateStage::Idle);
        }
        let Some((id, media)) = self.title else { return };
        self.listing.touch(self.names.as_ref(), id, media);
        if let Some(plat) = self.plat.upgrade() {
            plat.wake();
        }
    }
}

impl Plat {
    /// Runs `read` on the title list, listed first if needed.
    pub(super) fn read_titles<T>(&self, read: impl FnOnce(&[Title]) -> T) -> io::Result<T> {
        let storages = self.storages();
        let began = Instant::now();
        let (lent, listed) = self.titles.listed(self.names.as_ref(), storages.as_deref().map(as_fs), read)?;
        if let Some(listed) = listed.filter(|_| self.is_verbose.load(Ordering::Relaxed)) {
            self.notes.locked().push(Note::title_scan_stats(&listed.stats(began.elapsed())));
        }
        self.wake();
        Ok(lent)
    }

    /// Where dates and kept readings are read, while open.
    fn storages(&self) -> Option<Arc<Storages>> {
        self.feed.locked().as_ref().and_then(|feed| feed.storages.upgrade())
    }

    /// What starts a reader: this platform, once shared.
    pub(super) fn me(&self) -> Weak<Plat> {
        self.feed.locked().as_ref().map_or_else(Weak::new, |feed| feed.plat.clone())
    }

    /// Starts a reader when titles wait and none runs.
    pub(super) fn wake(&self) {
        let feed = self.feed.locked();
        let Some((plat, state)) = feed.as_ref().and_then(|feed| Some((feed.plat.upgrade()?, feed.state.upgrade()?)))
        else {
            return;
        };
        drop(feed);
        if !self.titles.claim() {
            return;
        }
        let read = Box::new(move || plat.read_waiting(&state));
        if self.spawn(Worker::Titles, read).is_err() {
            self.titles.release();
        }
    }

    /// The reader's run, on its own thread.
    fn read_waiting(&self, state: &Arc<State>) {
        if !self.banner_checked.swap(true, Ordering::Relaxed) {
            server::titles::banner::check_own(self, state);
        }
        let storages = self.storages();
        let is_verbose = self.is_verbose.load(Ordering::Relaxed);
        server::titles::scan(&self.titles, self.names.as_ref(), state, storages.as_deref().map(as_fs), is_verbose);
    }

    /// Looks for forwarders' games again, as after file changes.
    pub fn recheck_games(&self) {
        self.titles.recheck();
        self.wake();
    }

    /// Reads the titles' rows of a new games table.
    pub fn reread_facts(&self) {
        self.titles.table_changed();
        self.wake();
    }

    /// Lists one title again: installed, updated or removed.
    pub(super) fn touch(&self, id: u64, media: Media) {
        self.titles.touch(self.names.as_ref(), id, media);
        self.wake();
    }

    /// The console's language, as icon files number them.
    pub fn icon_language(&self) -> usize {
        self.names.language()
    }

    /// How far an update of the running app has come.
    pub fn update_stage(&self) -> UpdateStage {
        self.stage.load()
    }

    /// Lists and reads titles on another thread, one at once.
    pub fn load_titles(self: &Arc<Self>, state: &Arc<State>, storages: &Arc<Storages>) {
        let feed =
            Feed { plat: Arc::downgrade(self), state: Arc::downgrade(state), storages: Arc::downgrade(storages) };
        *self.feed.locked() = Some(feed);
        self.wake();
    }
}

fn as_fs(storages: &Storages) -> &dyn Fs {
    storages
}
