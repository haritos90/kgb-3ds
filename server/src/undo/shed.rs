//! Entries leaving the space: the oldest, one, all, or strays.

use std::io;
use std::sync::Arc;

use super::index::{self, Adopted, Stored};
use super::record::{Book, Entry, Kind as ItemKind, stored_at};
use super::{ENTRIES_MAX, ITEMS_MAX, full, is_full, open, publish};
use crate::card;
use crate::failure::{Failure, Fault};
use crate::paths;
use crate::platform::Fs;
use crate::state::{Job, JobEnd, Kind, Note, Reach, Short, State, Subject, Transfer, UndoSummary};

/// No card's cluster is larger; rounding up by it overstates.
const CLUSTER_MOST: u64 = 256 << 10;
/// Folder levels measured; deeper means unknown.
const DEPTH_MOST: usize = 32;
/// Bytes of one row of a FAT folder table.
const ROW: u64 = 32;
/// Letters of a long name one row holds.
const ROW_LETTERS: u64 = 13;

/// Entries that may leave unasked; ticket copies never do.
fn droppable(book: &Book) -> impl Iterator<Item = &Entry> {
    book.entries.iter().filter(|entry| is_droppable(book, entry))
}

fn is_droppable(book: &Book, entry: &Entry) -> bool {
    !entry.holds_tickets() && !book.is_held(entry)
}

/// Takes the oldest `count` droppable entries off `book`.
#[inline(never)]
#[optimize(size)]
fn take_oldest(book: &mut Book, count: usize) -> Vec<Entry> {
    let mut gone = Vec::new();
    while gone.len() < count
        && let Some(at) = book.entries.iter().position(|entry| is_droppable(book, entry))
    {
        gone.push(book.entries.remove(at));
    }
    gone
}

/// Takes the oldest entries off `book` until it fits `limit`.
#[optimize(size)]
pub(super) fn overflow(book: &mut Book, limit: u64) -> Vec<Entry> {
    let (mut bytes, mut items, mut left) = (0, 0, 0);
    for entry in book.entries.iter().filter(|entry| !entry.holds_tickets()) {
        (bytes, items, left) = (bytes + entry.bytes(), items + entry.items.len(), left + 1);
    }
    let mut gone = 0;
    for entry in droppable(book) {
        if limit > 0 && bytes <= limit && left <= ENTRIES_MAX && items <= ITEMS_MAX {
            break;
        }
        (bytes, items, left, gone) = (bytes - entry.bytes(), items - entry.items.len(), left - 1, gone + 1);
    }
    take_oldest(book, gone)
}

/// What a smaller space would delete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Leaving {
    pub entries: usize,
    pub bytes: u64,
}

/// What a space of `limit` would delete now; nothing goes.
#[optimize(size)]
pub fn leaving(fs: &dyn Fs, state: &State, limit: u64) -> io::Result<Leaving> {
    let (_held, mut book) = open(fs, state)?;
    let gone = overflow(&mut book, limit);
    Ok(Leaving { entries: gone.len(), bytes: gone.iter().map(Entry::bytes).sum() })
}

/// What `limit` would delete from cached undo summaries.
#[optimize(size)]
pub fn leaving_from(entries: &[UndoSummary], limit: u64) -> Leaving {
    let droppable = || entries.iter().filter(|entry| entry.tickets == 0);
    let (mut bytes, mut items, mut left) = (0u64, 0usize, 0usize);
    for entry in droppable() {
        (bytes, items, left) = (bytes + entry.bytes, items + entry.paths.len(), left + 1);
    }
    let mut gone = Leaving::default();
    for entry in droppable() {
        if limit > 0 && bytes <= limit && left <= ENTRIES_MAX && items <= ITEMS_MAX {
            break;
        }
        (bytes, items, left) = (bytes - entry.bytes, items - entry.paths.len(), left - 1);
        gone.entries += 1;
        gone.bytes += entry.bytes;
    }
    gone
}

/// Removes a path that is no entry, counted on `transfer`.
#[inline(never)]
#[optimize(size)]
fn discard(fs: &dyn Fs, state: &State, path: &str, transfer: Option<&Transfer>) {
    state.log_err(index::remove(fs, path), |cause| Note::remove_failed(path, cause));
    if let Some(transfer) = transfer {
        transfer.add(1);
    }
}

/// Retires `gone`, writes `book`, then removes what they held.
#[inline(never)]
#[optimize(size)]
pub(super) fn settle(
    fs: &dyn Fs,
    state: &State,
    book: &Book,
    gone: &[Entry],
    transfer: Option<&Transfer>,
) -> io::Result<()> {
    let (mut retired, mut ids) = (Vec::new(), Vec::new());
    for entry in gone {
        ids.push(entry.id);
        match index::retire(fs, entry) {
            Ok(path) => retired.push(path),
            Err(error) => state.log(Note::remove_failed(&entry.folder(), &error)),
        }
    }
    let discard_all = |retired: &mut Vec<String>| {
        for path in retired.drain(..) {
            discard(fs, state, &path, transfer);
        }
    };
    let mut written = index::write(fs, book);
    // A full card has room for the index only then.
    if written.as_ref().is_err_and(is_full) && !retired.is_empty() {
        discard_all(&mut retired);
        written = index::write(fs, book);
    }
    written?;
    publish(state, book);
    state.forget_undo(&ids);
    discard_all(&mut retired);
    Ok(())
}

/// Whether an entry could leave for room; moves free none.
#[optimize(size)]
pub(super) fn can_free(book: &Book) -> bool {
    droppable(book).any(Entry::has_stored)
}

/// Deletes the oldest droppable entry for room; the index follows.
#[optimize(size)]
pub(super) fn free_oldest(fs: &dyn Fs, state: &State, book: &mut Book) {
    let gone = take_oldest(book, 1);
    for entry in &gone {
        match index::retire(fs, entry) {
            Ok(path) => discard(fs, state, &path, None),
            Err(error) => state.log(Note::remove_failed(&entry.folder(), &error)),
        }
        state.forget_undo(&[entry.id]);
    }
    log_dropped(state, &gone);
    publish(state, book);
}

/// Takes the entries leaving for `limit` off the card.
#[optimize(size)]
pub(super) fn rotate(fs: &dyn Fs, state: &State, book: &mut Book, limit: u64) -> io::Result<()> {
    let gone = overflow(book, limit);
    settle(fs, state, book, &gone, None)?;
    log_dropped(state, &gone);
    Ok(())
}

#[inline(never)]
#[optimize(size)]
fn log_dropped(state: &State, gone: &[Entry]) {
    if !gone.is_empty() {
        state.log(Note::undo_dropped(gone.len() as u64, gone.iter().map(Entry::bytes).sum()));
    }
}

/// What the question before a Forget said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warned {
    /// Nothing of tickets: entries keeping ticket copies stay.
    No,
    /// That the entry's ticket copies go for good.
    OfTickets,
}

/// Deletes entry `id` for good, as `warned` allows.
#[optimize(size)]
pub fn forget(fs: &dyn Fs, state: &State, id: u32, warned: Warned) -> io::Result<Entry> {
    forget_with(fs, state, id, warned, &mut |_| {})
}

/// Like `forget`; `found` hears of the entry before it goes.
#[inline(never)]
#[optimize(size)]
pub(super) fn forget_with(
    fs: &dyn Fs,
    state: &State,
    id: u32,
    warned: Warned,
    found: &mut dyn FnMut(&Entry),
) -> io::Result<Entry> {
    let (_held, mut book) = open(fs, state)?;
    let at = book.entries.iter().position(|entry| entry.id == id);
    let at = at.ok_or_else(|| Failure::UndoGone.io(io::ErrorKind::NotFound))?;
    if book.entries[at].holds_tickets() && warned != Warned::OfTickets {
        let refused = Failure::UndoHoldsTickets.io(io::ErrorKind::PermissionDenied);
        state.log(Note::undo_forget_failed(book.entries[at].subject(), &refused));
        return Err(refused);
    }
    let entry = book.entries.remove(at);
    found(&entry);
    settle(fs, state, &book, std::slice::from_ref(&entry), None)?;
    state.log(Note::undo_forgotten(entry.subject()));
    Ok(entry)
}

/// Oldest droppable entries that free `short` bytes; one at least.
#[optimize(size)]
fn freeing(book: &Book, short: u64) -> usize {
    let (mut freed, mut count) = (0, 0);
    for entry in droppable(book) {
        if freed >= short {
            break;
        }
        (freed, count) = (freed + entry.bytes(), count + 1);
    }
    count.max(1)
}

/// Bytes a file of `size` holds; unknown clusters overstate.
#[optimize(size)]
pub fn file_most(size: u64, cluster: Option<u64>) -> u64 {
    match cluster {
        Some(cluster) if cluster > 0 => size.div_ceil(cluster).saturating_mul(cluster),
        _ => size.div_ceil(CLUSTER_MOST).saturating_add(1).saturating_mul(CLUSTER_MOST),
    }
}

/// Most bytes the table of a folder holding `found` takes.
#[optimize(size)]
fn table_most(found: &[crate::platform::Entry]) -> u64 {
    let rows = |entry: &crate::platform::Entry| {
        let letters = u64::try_from(entry.name.encode_utf16().count()).unwrap_or(u64::MAX);
        letters.div_ceil(ROW_LETTERS).saturating_add(1)
    };
    found.iter().map(rows).fold(2, u64::saturating_add).saturating_mul(ROW)
}

/// Which side of the truth an estimate stays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bound {
    Least,
    Most,
}

/// Bytes freed by deleting `path`, cluster by cluster.
#[optimize(size)]
fn held(fs: &dyn Fs, path: &str, depth: usize, cluster: Option<u64>, bound: Bound) -> u64 {
    let mut found = Vec::new();
    let mut each = |entry| {
        found.push(entry);
        true
    };
    if depth == 0 || fs.list(path, &mut each).is_err() {
        return if bound == Bound::Most { u64::MAX } else { 0 };
    }
    let table = if bound == Bound::Most { file_most(table_most(&found), cluster) } else { 0 };
    let held = |entry: &crate::platform::Entry| {
        if entry.is_folder {
            held(fs, &paths::join(path, &entry.name), depth - 1, cluster, bound)
        } else if bound == Bound::Most || cluster.is_some() {
            file_most(entry.size, cluster)
        } else {
            entry.size
        }
    };
    found.iter().map(held).fold(table, u64::saturating_add)
}

/// Whether dropping every droppable entry could free `short` bytes.
#[optimize(size)]
pub(super) fn could_free(fs: &dyn Fs, book: &Book, short: u64, bound: Bound) -> bool {
    if droppable(book).map(Entry::bytes).sum::<u64>() >= short {
        return true;
    }
    let cluster = fs.cluster().filter(|bytes| *bytes > 0);
    // The index shrinks too, by at most what it holds.
    let index = fs.stat(index::INDEX).ok().filter(|_| bound == Bound::Most);
    let index = index.map_or(0, |found| file_most(found.size, cluster));
    let of = |entry: &Entry| if entry.has_stored() { held(fs, &entry.folder(), DEPTH_MOST, cluster, bound) } else { 0 };
    droppable(book).map(of).fold(index, u64::saturating_add) >= short
}

/// Drops the oldest for `short.now`, if all could free `short.whole`.
#[inline(never)]
#[optimize(size)]
pub(super) fn drop_for(fs: &dyn Fs, state: &State, book: &mut Book, short: Short, bound: Bound) -> io::Result<()> {
    // Too big even for an empty space: the history stays.
    if droppable(book).next().is_none() || !could_free(fs, book, short.whole, bound) {
        return Err(full());
    }
    let gone = take_oldest(book, freeing(book, short.now));
    settle(fs, state, book, &gone, None)?;
    log_dropped(state, &gone);
    Ok(())
}

/// Free bytes once the oldest entries left for `needed`.
#[inline(never)]
#[optimize(size)]
pub fn make_room(fs: &dyn Fs, state: &State, needed: u64) -> io::Result<u64> {
    if fs.space()?.free >= needed {
        return fs.space().map(|space| space.free);
    }
    let (_held, mut book) = open(fs, state)?;
    loop {
        let free = fs.space()?.free;
        let short = needed.saturating_sub(free);
        if short == 0 {
            return Ok(free);
        }
        match drop_for(fs, state, &mut book, Short { now: short, whole: short }, Bound::Most) {
            Err(error) if is_full(&error) => return Ok(free),
            dropped => dropped?,
        }
    }
}

/// What the folder holds that the index does not say.
#[derive(Default)]
struct Strays {
    /// Folders the index did not list, and the junk.
    adopted: Adopted,
    /// Listed entries whose folders are gone.
    is_stale: bool,
    /// No usable index: every folder was read instead.
    is_damaged: bool,
    /// Which entries that index listed is not known.
    is_unread: bool,
}

/// The index, and the strays beside it.
#[optimize(size)]
fn survey(fs: &dyn Fs) -> io::Result<(Book, Strays)> {
    let folder = index::folder(fs)?;
    let (mut book, is_damaged, is_unread) = match index::stored(fs)? {
        Stored::Book(book) => (book, false, false),
        Stored::Missing => (Book::default(), !folder.ids.is_empty(), false),
        Stored::Damaged => (Book::default(), true, true),
    };
    let listed = book.entries.len();
    book.entries.retain(|entry| !entry.has_stored() || folder.ids.contains(&entry.id));
    let is_stale = book.entries.len() < listed;
    let is_unknown = |id: &u32| book.entries.iter().all(|entry| entry.id != *id);
    let unknown: Vec<u32> = folder.ids.into_iter().filter(is_unknown).collect();
    let mut adopted = index::adopt_all(fs, unknown);
    adopted.junk.extend(folder.junk);
    Ok((book, Strays { adopted, is_stale, is_damaged, is_unread }))
}

/// Puts back files a cut took off their names, unreplaced.
#[optimize(size)]
fn put_back_cut(fs: &dyn Fs, state: &State, entry: &mut Entry) {
    let id = entry.id;
    entry.items.retain(|item| {
        let is_cut = item.kind == ItemKind::Replaced && matches!(card::metadata(fs, &item.path), Ok(None));
        // One that will not go back stays listed to restore.
        !is_cut || state.put_back(fs, &stored_at(id, item), &item.path).is_err()
    });
}

/// Tidies the space to `limit`, as a job when needed.
#[inline(never)]
#[optimize(size)]
pub fn sweep(fs: &dyn Fs, state: &Arc<State>, limit: u64) -> io::Result<()> {
    let held = state.undo_lock();
    let (mut book, strays) = survey(fs)?;
    book.held_from = *held;
    let Adopted { mut entries, mut junk, unreadable, unreadable_bytes, kept } = strays.adopted;
    if kept > 0 {
        state.log(Note::undo_unreadable_kept(kept));
    }
    // Never listed: a cut stopped each before its end.
    if !strays.is_unread {
        entries.iter_mut().for_each(|entry| put_back_cut(fs, state, entry));
        junk.extend(entries.extract_if(.., |entry| entry.items.is_empty()).map(|entry| entry.folder()));
    }
    let adopted = entries.len();
    for entry in entries {
        let at = book.entries.partition_point(|before| before.id < entry.id);
        book.entries.insert(at, entry);
    }
    book.next = book.next_id();
    let gone = overflow(&mut book, limit);
    let is_tidy = !strays.is_stale && !strays.is_damaged && adopted == 0 && junk.is_empty();
    if is_tidy && gone.is_empty() {
        publish(state, &book);
        return Ok(());
    }
    let active =
        state.begin(Job::new(Kind::Clear, Subject::UndoSpace), (gone.len() + junk.len()) as u64, Reach::Anywhere);
    if strays.is_damaged {
        state.log(Note::undo_index_rebuilt(book.entries.len() as u64));
    } else if adopted > 0 {
        state.log(Note::undo_adopted(adopted as u64));
    }
    if let Err(error) = settle(fs, state, &book, &gone, Some(&active.transfer)) {
        active.end(JobEnd::Failed(Fault::of_io(&error)));
        return Err(error);
    }
    log_dropped(state, &gone);
    for path in &junk {
        discard(fs, state, path, Some(&active.transfer));
    }
    if unreadable > 0 {
        state.log(Note::undo_unreadable(unreadable, unreadable_bytes));
    }
    if !junk.is_empty() {
        state.log(Note::undo_swept(junk.len() as u64));
    }
    active.end(JobEnd::Done);
    Ok(())
}
