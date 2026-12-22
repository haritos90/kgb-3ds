//! Titles marked to play later, kept in a small file.

use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{Catalogue, Game, TitleIds, lookup};
use crate::card::{self, dirs};
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::platform::Fs;
use crate::storage::PLAY_LATER_FILE;
use crate::title_id;

/// The most titles the list holds.
pub const ENTRIES_MAX: usize = 300;
/// The most bytes of a kept name.
pub const NAME_MAX_BYTES: usize = 128;
/// Bytes of the longest line: ID, time, name and separators.
const LINE_MAX_BYTES: usize = 16 + 1 + 20 + 1 + NAME_MAX_BYTES + 1;
/// The most bytes read; a longer file is refused.
const FILE_MAX_BYTES: u64 = 64 << 10;
/// Splits an entry's fields.
const FIELD_SEPARATOR: char = '\t';

const _: () = assert!(ENTRIES_MAX * LINE_MAX_BYTES <= FILE_MAX_BYTES as usize);

/// One change to the list at a time.
static CHANGING: Mutex<()> = Mutex::new(());
/// Moves with every change of the list.
static TURN: AtomicU32 = AtomicU32::new(0);

/// A title on the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    /// Seconds since 1970, by the console's clock.
    pub added: u64,
    /// As the table named it; shown when rows are gone.
    pub name: String,
}

/// Why a title was not added.
#[derive(Debug)]
pub enum Refusal {
    /// Installed titles are not marked.
    Installed,
    /// The list holds `ENTRIES_MAX` titles.
    Full,
    /// The card failed to read or write the list.
    Card(io::Error),
}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Refusal {
        Refusal::Card(error)
    }
}

/// `name` on one line, cut to `NAME_MAX_BYTES` between characters.
fn clean(name: &str) -> String {
    let spaced: String = name.chars().map(|character| if character.is_control() { ' ' } else { character }).collect();
    let trimmed = spaced.trim();
    trimmed[..trimmed.floor_char_boundary(NAME_MAX_BYTES)].trim_end().to_string()
}

fn entry(line: &str) -> Option<Entry> {
    let mut fields = line.trim_end_matches('\r').splitn(3, FIELD_SEPARATOR);
    let id = title_id::parse(fields.next()?)?;
    let added = fields.next()?.parse().ok()?;
    Some(Entry { id, added, name: clean(fields.next().unwrap_or_default()) })
}

/// Entries in the order added, under `CHANGING`; maybe none.
fn read(fs: &dyn Fs) -> io::Result<Vec<Entry>> {
    card::put_back(fs, PLAY_LATER_FILE)?;
    let bytes = match card::read_capped(fs, PLAY_LATER_FILE, FILE_MAX_BYTES) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read?,
    };
    let mut entries: Vec<Entry> = Vec::new();
    String::from_utf8_lossy(&bytes).lines().filter_map(entry).for_each(|found| {
        if entries.len() < ENTRIES_MAX && !entries.iter().any(|kept| kept.id == found.id) {
            entries.push(found);
        }
    });
    Ok(entries)
}

/// Writes the list whole, then moves the turn.
fn write(fs: &dyn Fs, entries: &[Entry]) -> io::Result<()> {
    let line = |entry: &Entry| {
        format!("{}{FIELD_SEPARATOR}{}{FIELD_SEPARATOR}{}\n", title_id::hex(entry.id), entry.added, entry.name)
    };
    let text: String = entries.iter().map(line).collect();
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, PLAY_LATER_FILE, text.as_bytes())?;
    TURN.fetch_add(1, Ordering::Release);
    Ok(())
}

/// Moves with every change; another number means: read again.
pub fn turn() -> u32 {
    TURN.load(Ordering::Acquire)
}

/// The list, newest first: the last added leads.
pub fn entries(fs: &dyn Fs) -> io::Result<Vec<Entry>> {
    let _changing = CHANGING.locked();
    let mut entries = read(fs)?;
    entries.reverse();
    Ok(entries)
}

/// The listed titles, to mark rows by.
pub fn ids(fs: &dyn Fs) -> io::Result<TitleIds> {
    let _changing = CHANGING.locked();
    Ok(TitleIds::new(read(fs)?.iter().map(|entry| entry.id)))
}

/// Adds `id` at `added`; false when it was listed already.
pub fn add(fs: &dyn Fs, id: u64, name: &str, added: u64, installed: &TitleIds) -> Result<bool, Refusal> {
    if installed.contains(id) {
        return Err(Refusal::Installed);
    }
    let _changing = CHANGING.locked();
    let mut entries = read(fs)?;
    if entries.iter().any(|entry| entry.id == id) {
        return Ok(false);
    }
    if entries.len() >= ENTRIES_MAX {
        return Err(Refusal::Full);
    }
    entries.push(Entry { id, added, name: clean(name) });
    write(fs, &entries)?;
    Ok(true)
}

/// Takes `id` off the list; false when it was absent.
pub fn remove(fs: &dyn Fs, id: u64) -> io::Result<bool> {
    let _changing = CHANGING.locked();
    let mut entries = read(fs)?;
    let count = entries.len();
    entries.retain(|entry| entry.id != id);
    if entries.len() == count {
        return Ok(false);
    }
    write(fs, &entries)?;
    Ok(true)
}

/// A listed title and what the table says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    pub entry: Entry,
    /// None when the table lacks the row, or is missing.
    pub game: Option<Game>,
    pub is_installed: bool,
}

impl Marked {
    /// As the table names it now, else as it did.
    pub fn name(&self) -> &str {
        self.game.as_ref().map_or(&self.entry.name, |game| &game.name)
    }
}

/// The list, newest first, joined with the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    /// The card holds a table that could be read.
    pub has_table: bool,
    pub marked: Vec<Marked>,
}

/// Joins the list by `catalogue`, else by the whole table.
pub fn listing(fs: &dyn Fs, catalogue: Option<&Catalogue>, installed: &TitleIds) -> io::Result<Listing> {
    let entries = entries(fs)?;
    let ids = TitleIds::new(entries.iter().map(|entry| entry.id));
    let games = match lookup(fs, catalogue, &ids) {
        Err(error) if matches!(Failure::carried(&error), Some(Failure::InvalidData)) => None,
        found => found?,
    };
    let has_table = games.is_some();
    let mut games = games.unwrap_or_default();
    let mut game = |id: u64| games.iter().position(|game| game.id == id).map(|at| games.swap_remove(at));
    let marked = entries.into_iter().map(|entry| Marked {
        game: game(entry.id),
        is_installed: installed.contains(entry.id),
        entry,
    });
    Ok(Listing { has_table, marked: marked.collect() })
}
