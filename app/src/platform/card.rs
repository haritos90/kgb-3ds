//! The game card slot, its watcher and icon metadata.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::lock::LockExt;
use server::platform::{Fs, Named, Threads, Title, Worker};
use server::state::Note;
use server::storage::GameCardSlot;
use ui::Label;
use ui::model::Icon;

/// Reads of a new card before it shows unread.
const READ_TRIES: u32 = 5;

/// What the slot holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Slot {
    #[default]
    Empty,
    /// A 3DS card.
    Ctr,
    /// A DS card.
    Twl,
}

/// The card in the slot, as read once.
pub struct Inserted {
    pub slot: Slot,
    /// A 3DS card's title, from the title manager.
    pub title: Option<Title>,
    pub meta: Option<Arc<Meta>>,
}

/// What a title's icon file says about it.
pub struct Meta {
    pub name: String,
    /// The long name, else the short one.
    pub full_name: String,
    pub publisher: String,
    /// 24 by 24.
    pub small: Icon,
    /// 48 by 48.
    pub large: Icon,
    /// Bits of the regions it is locked to.
    pub region: u32,
}

impl Meta {
    /// What the title list keeps of it.
    pub fn named(&self) -> Named {
        Named {
            name: self.name.clone(),
            full_name: Some(self.full_name.clone()).filter(|full| *full != self.name),
            publisher: self.publisher.clone(),
            small: self.small.clone(),
            region: self.region,
        }
    }
}

/// What a read of the card found.
pub struct CardRead {
    pub inserted: Inserted,
    /// Save data and RomFS; none for a DS card.
    pub files: Option<Arc<dyn Fs>>,
}

/// Releases `working` even if a card job panics.
struct Busy(Arc<CardWatcher>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.working.store(false, Ordering::Release);
    }
}

/// Follows the slot; a worker reads new cards.
#[derive(Default)]
pub struct CardWatcher {
    seen: Mutex<Slot>,
    /// Counts changes, so a late read is dropped.
    turn: AtomicU32,
    /// Moves when the slot changes or a card is read.
    shown: AtomicU32,
    inserted: Mutex<Option<Arc<Inserted>>>,
    /// The last look left work for the card's thread.
    has_work: AtomicBool,
    /// The card's thread is running.
    working: AtomicBool,
    tries: AtomicU32,
    /// A card's title left the slot; its row goes.
    is_list_stale: AtomicBool,
    /// The card's files, shared with every storages copy.
    files: GameCardSlot,
}

impl CardWatcher {
    /// The card in the slot, once read.
    pub fn game_card(&self) -> Option<Arc<Inserted>> {
        self.inserted.locked().clone()
    }

    /// Moves whenever the card shown may differ.
    pub fn stamp(&self) -> u32 {
        self.shown.load(Ordering::Acquire)
    }

    /// Where the storages find the card's files.
    pub fn files(&self) -> GameCardSlot {
        self.files.clone()
    }

    /// Starts a thread for work left; false if none started.
    pub fn watch(self: &Arc<Self>, threads: &dyn Threads, run: impl FnOnce(&CardWatcher) + Send + 'static) -> bool {
        if !self.has_work.load(Ordering::Acquire) || self.working.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.has_work.store(false, Ordering::Release);
        let guard = Busy(self.clone());
        let work = Box::new(move || {
            let guard = guard;
            run(&guard.0);
        });
        threads.spawn(Worker::Card, work).is_ok()
    }

    /// Probes the slot; a changed card leaves work.
    pub fn look(&self, probe: impl FnOnce() -> Slot) {
        let now = probe();
        let mut seen = self.seen.locked();
        if *seen != now {
            *seen = now;
            self.turn.fetch_add(1, Ordering::AcqRel);
            self.tries.store(0, Ordering::Relaxed);
            self.files.set(None);
            if self.inserted.locked().take().is_some_and(|gone| gone.title.is_some()) {
                self.is_list_stale.store(true, Ordering::Relaxed);
            }
            self.shown.fetch_add(1, Ordering::Release);
        }
        let has_work = self.is_list_stale.load(Ordering::Relaxed) || self.wants_read(now);
        self.has_work.store(has_work && !self.working.load(Ordering::Acquire), Ordering::Release);
    }

    /// Whether the card in `slot` waits to be read.
    fn wants_read(&self, slot: Slot) -> bool {
        slot != Slot::Empty && self.inserted.locked().is_none() && self.tries.load(Ordering::Relaxed) < READ_TRIES
    }

    /// Clears a gone card's title and reads a new card.
    pub fn work(
        &self,
        read: impl FnOnce(Slot) -> io::Result<CardRead>,
        mut on_title: impl FnMut(Option<Title>),
        on_note: impl FnOnce(Note),
    ) {
        let (now, turn) = {
            let seen = self.seen.locked();
            (*seen, self.turn.load(Ordering::Acquire))
        };
        // The title list's lock may wait out a listing.
        if self.is_list_stale.swap(false, Ordering::Relaxed) {
            on_title(None);
        }
        if self.wants_read(now) {
            self.read_card(now, turn, read, on_title, on_note);
        }
    }

    /// Reads the card; the last failed try shows it unread.
    fn read_card(
        &self,
        slot: Slot,
        turn: u32,
        read: impl FnOnce(Slot) -> io::Result<CardRead>,
        mut on_title: impl FnMut(Option<Title>),
        on_note: impl FnOnce(Note),
    ) {
        let found = match read(slot) {
            Ok(read) => Some(read),
            Err(error) if self.tries.fetch_add(1, Ordering::Relaxed) + 1 == READ_TRIES => {
                on_note(Note::service_unavailable(Label::ServiceGameCard, &error));
                Some(CardRead { inserted: Inserted { slot, title: None, meta: None }, files: None })
            }
            Err(_) => None,
        };
        let seen = self.seen.locked();
        let is_current = self.turn.load(Ordering::Acquire) == turn && *seen == slot;
        let listed = found.as_ref().filter(|_| is_current).and_then(|read| read.inserted.title.clone());
        if let Some(read) = found.filter(|_| is_current) {
            self.files.set(read.files);
            *self.inserted.locked() = Some(Arc::new(read.inserted));
            self.shown.fetch_add(1, Ordering::Release);
        }
        drop(seen);
        if listed.is_some() {
            on_title(listed);
        }
    }
}
