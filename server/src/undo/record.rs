//! Entries and items, and the lines that keep them.

use std::str::Split;

use super::covers;
use crate::card::{dirs, former};
use crate::paths;
use crate::platform;
use crate::state::Subject;
use crate::title_id;

/// The first line of the index and each entry's record.
const HEADER: &str = concat!(lang::app_id!(), " undo 1");
const FIELD: char = '\t';
const FOLDER_MARK: &str = "d";
const FILE_MARK: &str = "f";
/// Parts a moved file's size from its time.
const SEEN_MARK: char = '/';
/// Ends a kept ticket's name.
const TICKET_EXTENSION: &str = ".tik";
/// Each entry's own record, inside its folder.
pub(super) const INFO: &str = "info";
/// An empty file saying the folder holds ticket copies.
pub(super) const TICKETS_MARK: &str = "tickets";

/// What happened to an item, so how it comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Removed; kept whole in the space.
    Deleted,
    /// Replaced by new contents; the old kept.
    Replaced,
    /// Renamed or moved; nothing kept.
    Moved,
    /// A console ticket, kept whole; it comes back installed.
    Ticket,
}

impl Kind {
    #[optimize(size)]
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Deleted => "deleted",
            Kind::Replaced => "replaced",
            Kind::Moved => "moved",
            Kind::Ticket => "ticket",
        }
    }

    #[optimize(size)]
    fn of(word: &str) -> Option<Kind> {
        [Kind::Deleted, Kind::Replaced, Kind::Moved, Kind::Ticket].into_iter().find(|kind| kind.as_str() == word)
    }

    /// Whether its old contents sit in the space.
    #[optimize(size)]
    pub fn is_stored(self) -> bool {
        self != Kind::Moved
    }
}

/// The seconds between two times that FAT keeps.
pub const TIME_STEP: u64 = 2;

/// A file's size and time, to know it again.
#[derive(Clone, Copy, Debug, Eq)]
pub struct Seen {
    pub size: u64,
    /// Seconds since 1970, when the card tells.
    pub mtime: Option<u64>,
}

impl Seen {
    pub fn of(found: &platform::Entry) -> Seen {
        Seen { size: found.size, mtime: found.mtime }
    }
}

/// Equal once the card has kept both times.
impl PartialEq for Seen {
    fn eq(&self, other: &Seen) -> bool {
        self.size == other.size && is_one_time(self.mtime, other.mtime)
    }
}

/// Whether the card keeps both as one time.
pub fn is_one_time(one: Option<u64>, other: Option<u64>) -> bool {
    let step = |time: Option<u64>| time.map(|seconds| seconds / TIME_STEP);
    step(one) == step(other)
}

/// One file or folder an entry brings back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// The name it is kept under, inside its entry.
    pub at: u32,
    /// Where it was.
    pub path: String,
    /// Where a moved item went.
    pub to: Option<String>,
    pub is_folder: bool,
    /// What it holds in the space; none for a move.
    pub bytes: u64,
    /// A moved file as it was; it returns only unchanged.
    pub seen: Option<Seen>,
}

impl Item {
    /// A file or folder about to leave `path`.
    #[optimize(size)]
    pub fn stored(kind: Kind, path: &str, is_folder: bool, bytes: u64) -> Item {
        Item { kind, at: 0, path: path.into(), to: None, is_folder, bytes, seen: None }
    }

    /// A ticket of `title`, `bytes` long, leaving the console.
    #[optimize(size)]
    pub fn ticket(title: u64, bytes: u64) -> Item {
        Item::stored(Kind::Ticket, &ticket_name(title), false, bytes)
    }

    /// `from` renamed or moved to `to`.
    #[optimize(size)]
    pub fn moved(from: &str, to: &str, is_folder: bool) -> Item {
        Item { kind: Kind::Moved, at: 0, path: from.into(), to: Some(to.into()), is_folder, bytes: 0, seen: None }
    }

    /// Whether it left `folder` or, moved, went there.
    #[optimize(size)]
    fn touches(&self, folder: &str) -> bool {
        let is_in = |path: &str| paths::is_same(paths::parent(path), folder);
        self.kind != Kind::Ticket && (is_in(&self.path) || self.to.as_deref().is_some_and(is_in))
    }
}

/// One change that can be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: u32,
    /// Seconds since 1970.
    pub when: u64,
    pub items: Vec<Item>,
}

impl Entry {
    /// Its folder in the space.
    #[optimize(size)]
    pub fn folder(&self) -> String {
        folder_of(self.id)
    }

    /// Where `item` is kept.
    #[optimize(size)]
    pub fn stored(&self, item: &Item) -> String {
        stored_at(self.id, item)
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|item| item.bytes).fold(0, u64::saturating_add)
    }

    /// Console tickets it keeps; then it leaves only when asked.
    #[optimize(size)]
    pub fn tickets(&self) -> usize {
        self.items.iter().filter(|item| item.kind == Kind::Ticket).count()
    }

    #[optimize(size)]
    pub fn holds_tickets(&self) -> bool {
        self.tickets() > 0
    }

    /// Whether it keeps anything in its folder.
    #[optimize(size)]
    pub fn has_stored(&self) -> bool {
        self.items.iter().any(|item| item.kind.is_stored())
    }

    /// The one item by its name, else how many.
    #[optimize(size)]
    pub fn subject(&self) -> Subject {
        subject_of(&self.items)
    }

    /// Whether it changed something in `folder`.
    #[optimize(size)]
    pub fn touches(&self, folder: &str) -> bool {
        self.items.iter().any(|item| item.touches(folder))
    }
}

/// The one item by its path, else how many, where.
#[inline(never)]
#[optimize(size)]
pub fn subject_of(items: &[Item]) -> Subject {
    Subject::of(&items.iter().map(|item| item.path.clone()).collect::<Vec<_>>())
}

/// The folder of the entry `id`.
#[inline(never)]
#[optimize(size)]
pub(super) fn folder_of(id: u32) -> String {
    format!("{}/{id}", dirs::UNDO)
}

/// Where entry `id` keeps `item`.
#[inline(never)]
#[optimize(size)]
pub(super) fn stored_at(id: u32, item: &Item) -> String {
    format!("{}/{id}/{}", dirs::UNDO, item.at)
}

/// One item's line, without its end.
#[optimize(size)]
fn line_of(entry: &Entry, item: &Item) -> String {
    let mark = if item.is_folder { FOLDER_MARK } else { FILE_MARK };
    let to = item.to.as_deref().unwrap_or_default();
    let (id, at, when, kind, bytes, path) = (entry.id, item.at, entry.when, item.kind.as_str(), item.bytes, &item.path);
    let line = format!("{id}\t{at}\t{when}\t{kind}\t{mark}\t{bytes}\t{path}\t{to}");
    match item.seen {
        Some(Seen { size, mtime }) => {
            format!("{line}\t{size}{SEEN_MARK}{}", mtime.map_or_default(|seconds| seconds.to_string()))
        }
        None => line,
    }
}

/// The entries and the next id, as the index holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Book {
    /// Ids are never given twice.
    pub next: u32,
    /// Oldest first.
    pub entries: Vec<Entry>,
    /// Entries from this id on stay, whatever needs room.
    pub held_from: Option<u32>,
}

impl Book {
    /// Whether `entry` stays for as long as a run lasts.
    pub fn is_held(&self, entry: &Entry) -> bool {
        self.held_from.is_some_and(|from| entry.id >= from)
    }

    /// The id the next entry takes.
    #[optimize(size)]
    pub fn next_id(&self) -> u32 {
        let after_last = self.entries.last().map_or(1, |last| last.id.saturating_add(1));
        self.next.max(after_last).max(1)
    }
}

/// Adds `entry`'s lines to `text`.
#[inline(never)]
#[optimize(size)]
fn push_lines(text: &mut String, entry: &Entry) {
    for item in &entry.items {
        text.push_str(&line_of(entry, item));
        text.push('\n');
    }
}

/// The header, the next id, then a line per item.
#[optimize(size)]
pub(super) fn text<'a>(next: u32, entries: impl IntoIterator<Item = &'a Entry>) -> String {
    let mut text = format!("{HEADER}{FIELD}{next}\n");
    entries.into_iter().for_each(|entry| push_lines(&mut text, entry));
    text
}

/// Whether `header` opens a record, today's or a former id's.
fn is_header(header: &str) -> bool {
    let tail = HEADER.get(crate::ID.len()..).unwrap_or_default();
    header == HEADER || header.strip_suffix(tail).is_some_and(former::is_former)
}

/// A kept ticket's name: its title ID, then `.tik`.
#[optimize(size)]
fn ticket_name(title: u64) -> String {
    format!("{}{TICKET_EXTENSION}", title_id::hex(title))
}

/// Whether a ticket item bears a `ticket_name` name, alone.
#[optimize(size)]
fn is_ticket(path: &str, to: Option<&str>, is_folder: bool) -> bool {
    let title = path.strip_suffix(TICKET_EXTENSION).and_then(title_id::parse);
    title.is_some_and(|title| ticket_name(title) == path) && to.is_none() && !is_folder
}

/// Whether `item`'s paths are ones the space keeps.
#[optimize(size)]
pub(super) fn is_covered(item: &Item) -> bool {
    match item.kind {
        Kind::Ticket => is_ticket(&item.path, item.to.as_deref(), item.is_folder),
        _ => covers(&item.path) && item.to.as_deref().is_none_or(covers),
    }
}

/// Whether `path` is one the space may bring back.
#[optimize(size)]
fn is_restorable(path: &str) -> bool {
    paths::normalize(path).as_deref() == Some(path) && covers(path)
}

/// A field's number; one parser serves every width.
#[inline(never)]
#[optimize(size)]
fn digits(text: &str) -> Option<u64> {
    text.parse().ok()
}

/// A field's number in the width `T` holds.
#[optimize(size)]
fn number<T: TryFrom<u64>>(text: &str) -> Option<T> {
    T::try_from(digits(text)?).ok()
}

/// The next field; one copy of the split serves all.
#[inline(never)]
#[optimize(size)]
fn field<'a>(fields: &mut Split<'a, char>) -> Option<&'a str> {
    fields.next()
}

/// One line's entry fields and item.
#[optimize(size)]
fn line(text: &str) -> Option<(u32, u64, Item)> {
    let mut fields = text.split(FIELD);
    let mut next = || field(&mut fields);
    let id = number(next()?)?;
    let at = number(next()?)?;
    let when = number(next()?)?;
    let kind = Kind::of(next()?)?;
    let dir = match next()? {
        FOLDER_MARK => true,
        FILE_MARK => false,
        _ => return None,
    };
    let bytes = number(next()?)?;
    let path = next()?.to_string();
    let to = Some(next()?).filter(|to| !to.is_empty()).map(str::to_string);
    let seen = match next() {
        Some(text) => Some(seen_of(text)?),
        None => None,
    };
    let is_placed = match kind {
        Kind::Ticket => is_ticket(&path, to.as_deref(), dir),
        _ => is_restorable(&path) && to.as_deref().is_none_or(is_restorable),
    };
    let is_whole = next().is_none() && is_placed;
    let is_sound = (kind == Kind::Moved) == to.is_some() && (kind.is_stored() || bytes == 0);
    let is_seen_sound = seen.is_none() || kind == Kind::Moved;
    (is_whole && is_sound && is_seen_sound).then_some((
        id,
        when,
        Item { kind, at, path, to, is_folder: dir, bytes, seen },
    ))
}

/// A seen field: size, the mark, the time if known.
#[optimize(size)]
fn seen_of(text: &str) -> Option<Seen> {
    let (size, mtime) = text.split_once(SEEN_MARK)?;
    let mtime = if mtime.is_empty() { None } else { Some(number(mtime)?) };
    Some(Seen { size: number(size)?, mtime })
}

/// What `text` holds; none when damaged.
#[inline(never)]
#[optimize(size)]
pub(super) fn parse(text: &str) -> Option<Book> {
    let mut lines = text.lines();
    let (header, next) = lines.next()?.split_once(FIELD)?;
    let next = number(next).filter(|_| is_header(header))?;
    let mut entries: Vec<Entry> = Vec::new();
    for found in lines.filter(|line| !line.is_empty()) {
        let (id, when, item) = line(found)?;
        match entries.last_mut() {
            Some(last) if last.id == id => {
                let is_next = last.items.last().is_some_and(|before| before.at < item.at);
                if !is_next || last.when != when {
                    return None;
                }
                last.items.push(item);
            }
            Some(last) if last.id > id => return None,
            _ => entries.push(Entry { id, when, items: vec![item] }),
        }
    }
    Some(Book { next, entries, held_from: None })
}
