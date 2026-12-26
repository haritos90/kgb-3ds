//! The undo space: deleted and replaced files, kept for restoring.

mod index;
mod jobs;
mod keep;
mod record;
mod restore;
mod room;
mod shed;

use std::io;
use std::sync::{Arc, MutexGuard};

use crate::card::TITLE_DATA;
use crate::config::{Settings, UNDO_SPACE_OFFERED};
use crate::failure::Failure;
use crate::paths;
use crate::platform::Fs;
use crate::state::{Note, State, Subject, UndoSummary};
use crate::storage::{Storage, holds_kept, is_undo};

use self::index::Stored;
use self::record::Book;

pub use self::jobs::{forget_job, restore_in_job, restore_job};
pub use self::keep::{Allowance, Deleting, Keeping, note_moves, would_keep};
pub use self::record::{Entry, Item, Kind, Seen, TIME_STEP, is_one_time, subject_of};
pub use self::restore::{Placed, Restored, restore};
pub use self::room::{Cluster, Room, Takes, create, has_room, sd_full, spare};
pub use self::shed::{Leaving, Warned, file_most, forget, leaving, leaving_from, sweep};

/// Most entries kept; the oldest leave first.
pub const ENTRIES_MAX: usize = 200;
/// Most items in all entries, so the index stays small.
const ITEMS_MAX: usize = 4000;
/// Most ticket copies kept; they never leave unasked.
pub const TICKETS_MAX: usize = 2000;

/// The space's size in bytes; nothing while off.
#[optimize(size)]
pub fn limit(settings: &Settings) -> u64 {
    if UNDO_SPACE_OFFERED { settings.undo_space.bytes() } else { 0 }
}

/// The space's size now, read from `state`'s settings.
#[inline(never)]
#[optimize(size)]
pub fn limit_now(state: &State) -> u64 {
    limit(&state.settings())
}

/// Whether a change to `path` can be kept.
#[optimize(size)]
pub fn covers(path: &str) -> bool {
    let is_title_data = paths::is_same(path, TITLE_DATA) || paths::is_inside(TITLE_DATA, path);
    let is_own = holds_kept(path) || is_undo(path) || paths::is_junk(path);
    Storage::of(path) == Some(Storage::Sd) && !is_own && !is_title_data
}

/// Whether `error` says the card has no room.
#[optimize(size)]
pub fn is_full(error: &io::Error) -> bool {
    let carried = Failure::carried(error);
    error.kind() == io::ErrorKind::StorageFull || matches!(carried, Some(Failure::StorageFull | Failure::SdFull))
}

/// The card has no room.
fn full() -> io::Error {
    Failure::StorageFull.io(io::ErrorKind::StorageFull)
}

/// Logs that the space did not take `what`.
#[optimize(size)]
pub fn not_kept(state: &State, what: Subject, error: &io::Error) {
    state.log(Note::undo_not_kept(what, error));
}

/// Logs a failed keep; only a full card passes.
#[optimize(size)]
pub fn delete_unkept(state: &State, what: Subject, error: io::Error) -> io::Result<()> {
    not_kept(state, what, &error);
    if is_full(&error) { Ok(()) } else { Err(error) }
}

/// Publishes `book`'s next id, and its entries for the UI.
#[optimize(size)]
fn publish(state: &State, book: &Book) {
    let entries = book
        .entries
        .iter()
        .map(|entry| UndoSummary {
            id: entry.id,
            paths: entry.items.iter().map(|item| item.path.clone()).collect(),
            folders: entry.items.iter().filter(|item| item.is_folder).count(),
            bytes: entry.bytes(),
            tickets: entry.tickets(),
        })
        .collect();
    state.set_undo_snapshot(entries);
    state.rooms().next_entry = Some(book.next_id());
}

/// Locks the space; its book, rebuilt when the index fails.
#[inline(never)]
#[optimize(size)]
fn open<'a>(fs: &dyn Fs, state: &'a State) -> io::Result<(MutexGuard<'a, Option<u32>>, Book)> {
    let held = state.undo_lock();
    let mut book = match index::stored(fs)? {
        Stored::Book(book) => book,
        Stored::Missing => rebuild(fs, state, false)?,
        Stored::Damaged => rebuild(fs, state, true)?,
    };
    book.held_from = *held;
    publish(state, &book);
    Ok((held, book))
}

/// Entries made while this lives never leave for room.
pub struct Hold(Arc<State>);

/// Holds every entry made from now on.
pub fn hold(fs: &dyn Fs, state: &Arc<State>) -> Hold {
    // An unread book gives no id: every entry stays.
    let next = open(fs, state).map_or(0, |(_held, book)| book.next_id());
    *state.undo_lock() = Some(next);
    Hold(state.clone())
}

impl Drop for Hold {
    fn drop(&mut self) {
        *self.0.undo_lock() = None;
    }
}

/// A new index from the entries' own records.
#[inline(never)]
#[optimize(size)]
fn rebuild(fs: &dyn Fs, state: &State, is_damaged: bool) -> io::Result<Book> {
    let ids = index::folder(fs)?.ids;
    if ids.is_empty() && !is_damaged {
        return Ok(Book::default());
    }
    let next = ids.iter().max().map_or(1, |id| id.saturating_add(1));
    let book = Book { next, entries: index::adopt_all(fs, ids).entries, held_from: None };
    index::write(fs, &book)?;
    state.log(Note::undo_index_rebuilt(book.entries.len() as u64));
    Ok(book)
}

/// Ticket copies the space keeps now.
#[optimize(size)]
pub fn tickets_kept(fs: &dyn Fs, state: &State) -> io::Result<usize> {
    Ok(entries(fs, state)?.iter().map(Entry::tickets).sum())
}

/// Every entry, oldest first.
#[optimize(size)]
pub fn entries(fs: &dyn Fs, state: &State) -> io::Result<Vec<Entry>> {
    let (_held, book) = open(fs, state)?;
    Ok(book.entries)
}

#[cfg(test)]
mod tests;
