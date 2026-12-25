//! One change on its way into the space.

use std::io;
use std::sync::MutexGuard;

use super::index;
use super::record::{Book, Entry, Item, Kind, Seen, folder_of, is_covered, subject_of};
use super::shed::{can_free, free_oldest, rotate};
use super::{ENTRIES_MAX, ITEMS_MAX, delete_unkept, is_full, limit_now, not_kept, open};
use crate::card::{self, dirs};
use crate::failure::Failure;
use crate::platform::Fs;
use crate::state::{Note, State, Subject, Transfer};
use crate::time;

/// Records `moves` already made as one entry to undo.
#[inline(never)]
#[optimize(size)]
pub fn note_moves(
    fs: &dyn Fs,
    state: &State,
    moves: Vec<Item>,
    transfer: Option<&Transfer>,
) -> io::Result<Option<u32>> {
    let Some(mut keeping) = Keeping::plan(fs, state, limit_now(state), moves)? else { return Ok(None) };
    (0..keeping.done.len()).for_each(|at| keeping.moved(at));
    keeping.close(transfer)
}

/// Files deleted as one entry, kept when they fit.
pub struct Deleting<'a> {
    fs: &'a dyn Fs,
    state: &'a State,
    keeping: Result<Option<Keeping<'a>>, Failure>,
}

impl<'a> Deleting<'a> {
    /// Plans deleting the files `items` name; unkept, they go forever.
    #[optimize(size)]
    pub fn plan(fs: &'a dyn Fs, state: &'a State, items: Vec<Item>) -> Deleting<'a> {
        let what = subject_of(&items);
        let keeping = Keeping::plan_delete(Some(fs), state, items, what);
        Deleting { fs, state, keeping }
    }

    /// Deletes item `at`: into the space, or forever.
    #[optimize(size)]
    pub fn delete(&mut self, at: usize, path: &str) -> io::Result<()> {
        let keeping = match &mut self.keeping {
            Ok(Some(keeping)) => keeping,
            Ok(None) => return self.fs.remove_file(path),
            Err(failure) => return Err(failure.io(io::ErrorKind::Other)),
        };
        match keeping.store(at) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                delete_unkept(self.state, Subject::Name(crate::paths::name(path).into()), error)?;
                self.fs.remove_file(path)
            }
            stored => stored,
        }
    }

    /// Lists what was kept on `transfer`'s job; logs failures.
    #[optimize(size)]
    pub fn close(self, transfer: &Transfer) {
        if let Ok(Some(keeping)) = self.keeping {
            keeping.close_logged(transfer);
        }
    }
}

/// Whether a space of `limit` takes `items` as one entry.
#[optimize(size)]
pub fn would_keep(limit: u64, items: &[Item]) -> bool {
    let bytes: u64 = items.iter().map(|item| item.bytes).sum();
    limit > 0 && bytes <= limit && items.len() <= ITEMS_MAX && items.iter().all(is_covered)
}

/// What the space still takes beside the entries it holds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Allowance {
    bytes: u64,
    items: usize,
}

impl Allowance {
    /// What a change made now may keep; nothing while off.
    pub fn now(fs: &dyn Fs, state: &State) -> io::Result<Allowance> {
        let limit = limit_now(state);
        if limit == 0 {
            return Ok(Allowance::default());
        }
        let (_held, book) = open(fs, state)?;
        let held = || book.entries.iter().filter(|entry| book.is_held(entry) && !entry.holds_tickets());
        let bytes = limit.saturating_sub(held().map(Entry::bytes).sum());
        let items = ITEMS_MAX.saturating_sub(held().map(|entry| entry.items.len()).sum());
        Ok(Allowance { bytes, items: if held().count() < ENTRIES_MAX { items } else { 0 } })
    }

    /// Whether it takes nothing at all, as while undo is off.
    pub fn is_empty(&self) -> bool {
        self.bytes == 0 || self.items == 0
    }

    /// Whether `item` is kept too; then it counts.
    pub fn takes(&mut self, item: &Item) -> bool {
        let is_taken = self.items > 0 && item.bytes <= self.bytes && is_covered(item);
        if is_taken {
            (self.bytes, self.items) = (self.bytes - item.bytes, self.items - 1);
        }
        is_taken
    }
}

/// Ids tried past one a stray folder holds.
const ID_TRIES: u32 = 16;

/// A change whose items move into the space, then listed.
pub struct Keeping<'a> {
    fs: &'a dyn Fs,
    state: &'a State,
    _held: MutexGuard<'a, Option<u32>>,
    book: Book,
    limit: u64,
    entry: Entry,
    /// Which items are in the space, or were moved.
    done: Vec<bool>,
}

/// Makes a new entry's folder; returns its id.
#[optimize(size)]
fn allocate(fs: &dyn Fs, book: &mut Book) -> io::Result<u32> {
    card::ensure_dirs(fs, dirs::UNDO)?;
    let first = book.next_id();
    for id in first..first.saturating_add(ID_TRIES) {
        match fs.mkdir(&folder_of(id)) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            made => {
                made?;
                book.next = id.saturating_add(1);
                return Ok(id);
            }
        }
    }
    Err(card::exists_already())
}

/// Makes the entry's folder and record, freeing room if needed.
#[optimize(size)]
fn prepare(fs: &dyn Fs, state: &State, book: &mut Book, entry: &mut Entry) -> io::Result<()> {
    loop {
        let made = allocate(fs, book).and_then(|id| {
            entry.id = id;
            let made = index::write_info(fs, entry).and_then(|()| index::mark_tickets(fs, entry));
            made.inspect_err(|_| card::discard(fs, &entry.folder()))
        });
        match made {
            Err(error) if is_full(&error) && can_free(book) => free_oldest(fs, state, book),
            made => return made,
        }
    }
}

/// Keeps the file at `path` as a new entry.
#[optimize(size)]
pub(super) fn keep_aside(
    fs: &dyn Fs,
    state: &State,
    book: &mut Book,
    path: &str,
    size: u64,
) -> io::Result<Option<u32>> {
    let limit = limit_now(state);
    let item = Item::stored(Kind::Replaced, path, false, size);
    if limit == 0 || size > limit || !is_covered(&item) {
        return Ok(None);
    }
    let mut entry = Entry { id: book.next_id(), when: time::now(), items: vec![item] };
    prepare(fs, state, book, &mut entry)?;
    if let Err(error) = fs.rename(path, &entry.stored(&entry.items[0])) {
        card::discard(fs, &entry.folder());
        return Err(error);
    }
    let id = entry.id;
    book.entries.push(entry);
    Ok(Some(id))
}

impl<'a> Keeping<'a> {
    /// Plans `items` within `limit`; none when off or too large.
    #[inline(never)]
    #[optimize(size)]
    pub fn plan(fs: &'a dyn Fs, state: &'a State, limit: u64, items: Vec<Item>) -> io::Result<Option<Keeping<'a>>> {
        if !would_keep(limit, &items) || items.is_empty() {
            return Ok(None);
        }
        let (held, mut book) = open(fs, state)?;
        let mut entry = Entry { id: book.next_id(), when: time::now(), items };
        for (at, item) in entry.items.iter_mut().enumerate() {
            item.at = at as u32;
        }
        // Moves alone are an index line, without a folder.
        if entry.has_stored() {
            prepare(fs, state, &mut book, &mut entry)?;
        } else {
            book.next = entry.id.saturating_add(1);
        }
        let done = vec![false; entry.items.len()];
        Ok(Some(Keeping { fs, state, _held: held, book, limit, entry, done }))
    }

    /// Plans `items` on `card`; logs why not as `what`.
    #[inline(never)]
    #[optimize(size)]
    pub fn plan_logged(
        card: Option<&'a dyn Fs>,
        state: &'a State,
        items: Vec<Item>,
        what: Subject,
    ) -> io::Result<Option<Self>> {
        let Some(card) = card else { return Ok(None) };
        let limit = limit_now(state);
        if limit > 0 && items.iter().all(is_covered) && !would_keep(limit, &items) {
            not_kept(state, what, &Failure::UndoNeeded.io(io::ErrorKind::StorageFull));
            return Ok(None);
        }
        Keeping::plan(card, state, limit, items).inspect_err(|error| not_kept(state, what, error))
    }

    /// Like `plan_logged`, for a delete a full card allows.
    #[inline(never)]
    #[optimize(size)]
    pub fn plan_delete(
        card: Option<&'a dyn Fs>,
        state: &'a State,
        items: Vec<Item>,
        what: Subject,
    ) -> Result<Option<Self>, Failure> {
        match Keeping::plan_logged(card, state, items, what) {
            Err(error) if is_full(&error) => Ok(None),
            planned => planned.map_err(|error| Failure::of_io(&error)),
        }
    }

    #[optimize(size)]
    pub fn items(&self) -> &[Item] {
        &self.entry.items
    }

    /// Moves item `at` into the space; a failure leaves it.
    #[optimize(size)]
    pub fn store(&mut self, at: usize) -> io::Result<()> {
        let item = &self.entry.items[at];
        self.fs.rename(&item.path, &self.entry.stored(item))?;
        self.done[at] = true;
        Ok(())
    }

    /// Stores `bytes` as item `at`, then reads them back.
    #[optimize(size)]
    pub fn write(&mut self, at: usize, bytes: &[u8]) -> io::Result<()> {
        let path = self.entry.stored(&self.entry.items[at]);
        card::write_whole(self.fs, &path, bytes)?;
        let read = card::read_capped(self.fs, &path, bytes.len() as u64 + 1);
        if read.as_deref().ok() != Some(bytes) {
            card::discard(self.fs, &path);
            return Err(read.err().unwrap_or_else(|| Failure::CopyDiffers.io(io::ErrorKind::InvalidData)));
        }
        self.entry.items[at].bytes = bytes.len() as u64;
        self.done[at] = true;
        Ok(())
    }

    /// Drops item `at`'s bytes; its original stayed after all.
    #[optimize(size)]
    pub fn unwrite(&mut self, at: usize) {
        card::discard(self.fs, &self.entry.stored(&self.entry.items[at]));
        self.done[at] = false;
    }

    /// Notes item `at`'s move as made, and the file's state.
    #[optimize(size)]
    pub fn moved(&mut self, at: usize) {
        let item = &mut self.entry.items[at];
        let found = item.to.as_deref().and_then(|to| self.fs.stat(to).ok()).filter(|found| !found.is_folder);
        item.seen = found.as_ref().map(Seen::of);
        self.done[at] = true;
    }

    /// Where item `at` is kept in the space.
    #[optimize(size)]
    pub fn stored(&self, at: usize) -> String {
        self.entry.stored(&self.entry.items[at])
    }

    /// Puts item `at` back after what followed it failed.
    #[optimize(size)]
    pub fn put_back(&mut self, at: usize) -> io::Result<()> {
        let item = &self.entry.items[at];
        self.fs.rename(&self.entry.stored(item), &item.path)?;
        self.done[at] = false;
        Ok(())
    }

    /// Like `close` on `transfer`'s job, logging a failure.
    #[inline(never)]
    #[optimize(size)]
    pub fn close_logged(self, transfer: &Transfer) {
        let state = self.state;
        state.log_err(self.close(Some(transfer)), Note::undo_save_failed);
    }

    /// Lists what was kept; the oldest leave past the limit.
    #[inline(never)]
    #[optimize(size)]
    pub fn close(self, transfer: Option<&Transfer>) -> io::Result<Option<u32>> {
        let Keeping { fs, state, mut book, limit, mut entry, done, .. } = self;
        let had_stored = entry.has_stored();
        let is_partial = done.contains(&false);
        let mut flags = done.iter();
        entry.items.retain(|_| flags.next() == Some(&true));
        if entry.items.is_empty() {
            if had_stored {
                card::discard(fs, &entry.folder());
            }
            return Ok(None);
        }
        if is_partial && entry.has_stored() {
            index::write_info(fs, &entry)?;
        }
        let id = entry.id;
        book.entries.push(entry);
        rotate(fs, state, &mut book, limit)?;
        if let Some(transfer) = transfer {
            transfer.set_undo(id);
        }
        Ok(Some(id))
    }
}
