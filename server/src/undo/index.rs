//! The index, read on demand, and the folders it lists.

use std::io;

use super::record::{self, Book, Entry, INFO, Item, Kind, TICKETS_MARK, folder_of, stored_at};
use crate::card::{self, dirs};
use crate::paths;
use crate::platform::Fs;

/// The index of every entry, beside their folders.
pub(super) const INDEX: &str = crate::card::app_path!("/undo/index");
/// Most bytes read of the index.
const INDEX_BYTES_MAX: u64 = 1 << 20;
/// Most bytes read of one entry's record.
const INFO_BYTES_MAX: u64 = 512 << 10;
/// What a folder is renamed to as it leaves.
const GONE_SUFFIX: &str = ".gone";

/// What the index said: entries, or nothing usable.
pub(super) enum Stored {
    Book(Book),
    /// There is no index.
    Missing,
    /// It does not read as an index.
    Damaged,
}

/// The index as it stands on the card.
#[optimize(size)]
pub(super) fn stored(fs: &dyn Fs) -> io::Result<Stored> {
    match card::read_kept(fs, INDEX, INDEX_BYTES_MAX) {
        Ok(bytes) => {
            let book = std::str::from_utf8(&bytes).ok().and_then(record::parse);
            Ok(book.map_or(Stored::Damaged, Stored::Book))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Stored::Missing),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Ok(Stored::Damaged),
        Err(error) => Err(error),
    }
}

/// Writes `entries` whole at `path`, as app files are.
#[inline(never)]
#[optimize(size)]
fn save(fs: &dyn Fs, path: &str, next: u32, entries: &[Entry]) -> io::Result<()> {
    card::write_whole(fs, path, record::text(next, entries).as_bytes())
}

/// Writes the index.
#[optimize(size)]
pub(super) fn write(fs: &dyn Fs, book: &Book) -> io::Result<()> {
    card::ensure_dirs(fs, dirs::UNDO)?;
    save(fs, INDEX, book.next, &book.entries)
}

/// Writes `entry`'s own record into its folder.
#[optimize(size)]
pub(super) fn write_info(fs: &dyn Fs, entry: &Entry) -> io::Result<()> {
    save(fs, &paths::join(&entry.folder(), INFO), entry.id.saturating_add(1), std::slice::from_ref(entry))
}

/// Marks a folder for ticket copies before the first lands.
#[optimize(size)]
pub(super) fn mark_tickets(fs: &dyn Fs, entry: &Entry) -> io::Result<()> {
    if !entry.holds_tickets() {
        return Ok(());
    }
    card::create_empty(fs, &paths::join(&entry.folder(), TICKETS_MARK))
}

/// Whether `found` says surely that nothing is there.
fn is_missing<T>(found: io::Result<T>) -> bool {
    matches!(found, Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// Whether entry `id`'s folder may hold ticket copies.
#[optimize(size)]
fn is_marked(fs: &dyn Fs, id: u32) -> bool {
    !is_missing(fs.stat(&paths::join(&folder_of(id), TICKETS_MARK)))
}

/// Whether entry `id`'s marked folder may hold a copy.
#[optimize(size)]
fn holds_copies(fs: &dyn Fs, id: u32) -> bool {
    if !is_marked(fs, id) {
        return false;
    }
    let mut is_numbered = false;
    let listed = fs.list(&folder_of(id), &mut |entry| {
        is_numbered = id_of(&entry.name).is_some();
        !is_numbered
    });
    is_numbered || listed.is_err()
}

/// What the space's folder holds besides the index.
#[derive(Default)]
pub(super) struct Folder {
    /// Entry folders by id, in no order.
    pub ids: Vec<u32>,
    /// Paths that are no entry.
    pub junk: Vec<String>,
}

/// Whether `path` is the index or what writing it leaves.
#[optimize(size)]
fn is_index(path: &str) -> bool {
    paths::is_same(path, INDEX) || card::is_left_by(path, INDEX)
}

/// The id a folder's name gives, written as ids are.
#[optimize(size)]
fn id_of(name: &str) -> Option<u32> {
    let is_plain = name.len() == 1 || !name.starts_with('0');
    name.bytes().all(|byte| byte.is_ascii_digit()).then(|| name.parse().ok()).flatten().filter(|_| is_plain)
}

/// Lists the space's folder; nothing when it is missing.
#[inline(never)]
#[optimize(size)]
pub(super) fn folder(fs: &dyn Fs) -> io::Result<Folder> {
    let mut found = Folder::default();
    let listed = fs.list(dirs::UNDO, &mut |entry| {
        let path = paths::join(dirs::UNDO, &entry.name);
        match id_of(&entry.name) {
            Some(id) if entry.is_folder => found.ids.push(id),
            _ if is_index(&path) => {}
            _ => found.junk.push(path),
        }
        true
    });
    match listed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Folder::default()),
        listed => listed.map(|()| found),
    }
}

/// Whether entry `id`'s `item` is still where kept.
#[optimize(size)]
fn is_present(fs: &dyn Fs, id: u32, item: &Item) -> bool {
    match (item.kind, &item.to) {
        (Kind::Moved, Some(to)) => fs.stat(to).is_ok(),
        (Kind::Moved, None) => false,
        // A possibly last copy goes only when surely absent.
        (Kind::Ticket, _) => !is_missing(fs.stat(&stored_at(id, item))),
        _ => fs.stat(&stored_at(id, item)).is_ok(),
    }
}

/// The record at `path` if it reads as entry `id`'s.
#[optimize(size)]
fn record_at(fs: &dyn Fs, path: &str, id: u32) -> Option<Entry> {
    let bytes = card::read_kept(fs, path, INFO_BYTES_MAX).ok()?;
    let mut entries = record::parse(std::str::from_utf8(&bytes).ok()?)?.entries;
    entries.pop().filter(|entry| entries.is_empty() && entry.id == id)
}

/// Entry `id`'s own record, or what its stopped rewrite left.
#[optimize(size)]
fn record_of(fs: &dyn Fs, id: u32) -> Option<Entry> {
    let info = paths::join(&folder_of(id), INFO);
    let [part, old_part] = card::part_paths(&info);
    [card::aside_path(&info), part, old_part]
        .iter()
        .fold(record_at(fs, &info, id), |found, left| found.or_else(|| record_at(fs, left, id)))
}

/// Bytes of the files under `path`; unreadable parts count none.
#[optimize(size)]
fn bytes_under(fs: &dyn Fs, path: &str) -> u64 {
    let mut found = Vec::new();
    let listed = fs.list(path, &mut |entry| {
        found.push(entry);
        found.len() < card::FOLDER_ENTRIES_MAX
    });
    let size = |entry: &crate::platform::Entry| {
        if entry.is_folder { bytes_under(fs, &paths::join(path, &entry.name)) } else { entry.size }
    };
    if listed.is_ok() { found.iter().map(size).sum() } else { 0 }
}

/// What entry `id`'s folder holds besides its record.
#[optimize(size)]
fn kept_bytes(fs: &dyn Fs, id: u32) -> u64 {
    let info = fs.stat(&paths::join(&folder_of(id), INFO)).map_or(0, |info| info.size);
    bytes_under(fs, &folder_of(id)).saturating_sub(info)
}

/// What reading the folders of entries gave.
#[derive(Default)]
pub(super) struct Adopted {
    /// Usable entries, oldest first.
    pub entries: Vec<Entry>,
    /// Folders that are no entry.
    pub junk: Vec<String>,
    /// Folders holding files but no readable record.
    pub unreadable: u64,
    /// The bytes those folders hold.
    pub unreadable_bytes: u64,
    /// Folders holding ticket copies that no usable record lists.
    pub kept: u64,
}

/// The entries `ids` describe, and the rest.
#[inline(never)]
#[optimize(size)]
pub(super) fn adopt_all(fs: &dyn Fs, mut ids: Vec<u32>) -> Adopted {
    ids.sort_unstable();
    let mut adopted = Adopted::default();
    for id in ids {
        let record = record_of(fs, id);
        let is_unread = record.is_none();
        if let Some(mut entry) = record {
            entry.items.retain(|item| is_present(fs, id, item));
            if !entry.items.is_empty() {
                adopted.entries.push(entry);
                continue;
            }
        }
        if holds_copies(fs, id) {
            // Their copies may be the only ones: they stay.
            adopted.kept += 1;
            continue;
        }
        if is_unread {
            let bytes = kept_bytes(fs, id);
            adopted.unreadable += u64::from(bytes > 0);
            adopted.unreadable_bytes += bytes;
        }
        adopted.junk.push(folder_of(id));
    }
    adopted
}

/// Renames `entry`'s folder out of the index's reach.
#[inline(never)]
#[optimize(size)]
pub(super) fn retire(fs: &dyn Fs, entry: &Entry) -> io::Result<String> {
    let folder = entry.folder();
    let gone = format!("{folder}{GONE_SUFFIX}");
    let renamed = match fs.rename(&folder, &gone) {
        // A leftover of an earlier stop holds the name.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            remove(fs, &gone).and_then(|()| fs.rename(&folder, &gone))
        }
        renamed => renamed,
    };
    match renamed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(gone),
        renamed => renamed.map(|()| gone),
    }
}

/// Removes a retired folder and all it holds.
#[optimize(size)]
pub(super) fn remove(fs: &dyn Fs, path: &str) -> io::Result<()> {
    match card::remove(fs, path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}
