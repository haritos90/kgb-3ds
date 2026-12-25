//! Making the index: one pass over the table, then sorts.

use std::cmp::Ordering;
use std::io;
use std::str;
use std::sync::{Mutex, MutexGuard};

use lang::search::{FOLD_GROWTH, from_letter, plain};
use sha2::{Digest, Sha256};

use super::index::{
    Catalogue, EDITION_BYTES, Edition, FACTS_BYTES, Head, Keyed, PLACE_BYTES, Place, RANK_BYTES, Stamp, changed,
};
use super::row::{LINE_MIN_BYTES, region_of};
use super::scan::{self, Placed};
use super::{CHUNK_BYTES, SortKey};
use crate::bytes::u32_le;
use crate::card::{self, dirs};
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::platform::Fs;
use crate::state::Transfer;
use crate::storage::{GAMES_FILE, GAMES_INDEX_FILE};

/// The largest table indexed.
pub const TABLE_MAX_BYTES: u64 = 4 << 20;
/// Bytes a gathered list grows by.
const STEP_BYTES: usize = 16 << 10;
/// The lists of `Gathered`, each with a step to spare.
const LISTS: usize = 7;
/// Bytes a row adds to `Gathered` besides its texts.
const GATHERED_ROW_BYTES: usize =
    FACTS_BYTES + PLACE_BYTES + 2 * size_of::<u32>() + size_of::<u16>() + size_of::<u64>() + TEXT_ENDS;
/// What ends a row's name and its publisher.
const TEXT_ENDS: usize = 2;
/// Bytes a row takes in the sorts and their results.
pub(super) const SORTED_ROW_BYTES: usize = 2 * size_of::<u16>() + SortKey::ALL.len() * RANK_BYTES + EDITION_BYTES;
// So twice the table's size always covers its rows.
const _: () = assert!(GATHERED_ROW_BYTES + SORTED_ROW_BYTES <= FOLD_GROWTH * LINE_MIN_BYTES);

/// One index is written at a time.
static BUILDING: Mutex<()> = Mutex::new(());

/// The most bytes `build` uses for `table` bytes.
pub const fn build_scratch_bytes(table: usize) -> usize {
    CHUNK_BYTES + LISTS * STEP_BYTES + FOLD_GROWTH * table
}

/// Makes room for `more` items, a step at a time.
fn make_room<T>(items: &mut Vec<T>, more: usize) -> io::Result<()> {
    if items.capacity() - items.len() >= more {
        return Ok(());
    }
    let step = more.max(STEP_BYTES / size_of::<T>());
    items.try_reserve_exact(step).map_err(|_| io::ErrorKind::OutOfMemory.into())
}

/// What the pass over the table gathers.
#[derive(Default)]
pub(super) struct Gathered {
    facts: Vec<u8>,
    places: Vec<u8>,
    /// Each row's name and publisher, folded: a line per row.
    texts: Vec<u8>,
    /// Where each row's name ends in `texts`.
    names: Vec<u32>,
    /// Where each row's line ends in `texts`.
    ends: Vec<u32>,
    /// Days from 1970; `u16::MAX` for none.
    days: Vec<u16>,
    /// Packed game codes; 0 for none.
    games: Vec<u64>,
}

impl Gathered {
    #[optimize(speed)]
    pub(super) fn add(&mut self, placed: &Placed<'_>) -> io::Result<()> {
        let too_large = |_| Failure::TooLarge.io(io::ErrorKind::FileTooLarge);
        let row = &placed.row;
        let at = u32::try_from(placed.at).map_err(too_large)?;
        let length = u16::try_from(placed.length).map_err(too_large)?;
        make_room(&mut self.facts, FACTS_BYTES)?;
        self.facts.extend(row.facts().to_le_bytes());
        make_room(&mut self.places, PLACE_BYTES)?;
        self.places.extend(Place { id: row.id, at, length }.to_bytes());
        make_room(&mut self.texts, FOLD_GROWTH * (row.name.len() + row.publisher.len()) + TEXT_ENDS)?;
        make_room(&mut self.names, 1)?;
        let (name, end) = (self.fold(&row.name, b'\t'), self.fold(&row.publisher, b'\n'));
        self.names.push(name);
        make_room(&mut self.ends, 1)?;
        self.ends.push(end);
        make_room(&mut self.days, 1)?;
        self.days.push(row.released.unwrap_or(u16::MAX));
        make_room(&mut self.games, 1)?;
        self.games.push(row.game_key());
        Ok(())
    }

    /// Adds `cell` as searched, then `end`; where the end lies.
    #[optimize(speed)]
    fn fold(&mut self, cell: &str, end: u8) -> u32 {
        plain(cell).for_each(|letter| self.texts.extend(letter.encode_utf8(&mut [0; 4]).as_bytes()));
        self.texts.push(end);
        self.texts.len() as u32 - 1
    }

    fn rows(&self) -> usize {
        self.ends.len()
    }

    /// The texts from byte `start` up to `end`.
    fn text(&self, start: u32, end: u32) -> &[u8] {
        self.texts.get(start as usize..end as usize).unwrap_or_default()
    }

    #[optimize(speed)]
    fn name(&self, row: u16) -> &[u8] {
        let row = usize::from(row);
        let start = row.checked_sub(1).map_or(0, |before| self.ends[before] + 1);
        self.text(start, self.names[row])
    }

    #[optimize(speed)]
    fn publisher(&self, row: u16) -> &[u8] {
        let row = usize::from(row);
        self.text(self.names[row] + 1, self.ends[row])
    }

    /// The bytes it holds.
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        let bytes = [&self.facts, &self.places, &self.texts].map(Vec::capacity);
        let ends = (self.names.capacity() + self.ends.capacity()) * size_of::<u32>();
        bytes.iter().sum::<usize>() + ends + self.days.capacity() * 2 + self.games.capacity() * 8
    }

    /// Each order, rows with values first; how many have one.
    fn orders(&self) -> ([Vec<u8>; SortKey::ALL.len()], Keyed) {
        let mut order: Vec<u16> = (0..self.rows() as u16).collect();
        let by_name = |row: &u16| {
            let name = self.name(*row);
            (name.is_empty(), lettered(name), name, *row)
        };
        sort_rows(&mut order, &|one, other| by_name(one).cmp(&by_name(other)));
        let name = bytes(&order);
        let mut rank = vec![0u16; order.len()];
        order.iter().zip(0..).for_each(|(row, place)| rank[usize::from(*row)] = place);
        let by_rank = |row: &u16| rank[usize::from(*row)];
        let by_publisher = |row: &u16| (self.publisher(*row).is_empty(), self.publisher(*row), by_rank(row));
        sort_rows(&mut order, &|one, other| by_publisher(one).cmp(&by_publisher(other)));
        let publisher = bytes(&order);
        let by_day = |row: &u16| (self.days[usize::from(*row)], by_rank(row));
        sort_rows(&mut order, &|one, other| by_day(one).cmp(&by_day(other)));
        let count = |has_value: &dyn Fn(u16) -> bool| order.iter().filter(|row| has_value(**row)).count() as u32;
        let keyed = Keyed {
            name: count(&|row| !self.name(row).is_empty()),
            publisher: count(&|row| !self.publisher(row).is_empty()),
            released: count(&|row| self.days[usize::from(row)] != u16::MAX),
        };
        ([name, publisher, bytes(&order)], keyed)
    }

    /// The rows game by game, each game's in table order.
    fn editions(&self) -> Vec<u8> {
        let game = |row: u16| self.games[usize::from(row)];
        let mut order: Vec<u16> = (0..self.rows() as u16).collect();
        sort_rows(&mut order, &|one, other| (game(*one), *one).cmp(&(game(*other), *other)));
        let mut bytes = Vec::with_capacity(order.len() * EDITION_BYTES);
        let mut last = 0;
        for row in order {
            // A row without a game code stands alone.
            let is_first = game(row) == 0 || game(row) != last;
            last = game(row);
            let region = u32_le(&self.facts, usize::from(row) * FACTS_BYTES).map_or(0, region_of);
            bytes.extend(Edition { row, is_first, region }.to_bytes());
        }
        bytes
    }
}

/// A `dyn` comparer links one sort for every order.
fn sort_rows(order: &mut [u16], compare: &dyn Fn(&u16, &u16) -> Ordering) {
    order.sort_unstable_by(compare);
}

/// `name` from its first letter or digit.
fn lettered(name: &[u8]) -> &[u8] {
    if name.first().is_some_and(u8::is_ascii_alphanumeric) {
        return name;
    }
    from_letter(str::from_utf8(name).unwrap_or_default()).as_bytes()
}

fn bytes(order: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(size_of_val(order));
    order.iter().for_each(|row| bytes.extend(row.to_le_bytes()));
    bytes
}

/// Holds others off until the index it makes is kept.
pub(super) fn alone() -> MutexGuard<'static, ()> {
    BUILDING.locked()
}

/// An index written beside the kept one, not yet used.
pub(super) struct Made {
    part: String,
    head: Head,
}

impl Made {
    pub(super) fn rows(&self) -> usize {
        self.head.rows()
    }

    /// The SHA-256 of the table it was made from.
    pub(super) fn sha256(&self) -> [u8; 32] {
        self.head.sha256
    }

    /// Puts the index in place, once its table is.
    pub(super) fn place(self, fs: &dyn Fs) -> io::Result<Catalogue> {
        if Stamp::of(fs, GAMES_FILE)? != Some(self.head.table) {
            // The card dated the table anew as it moved.
            return make(fs, GAMES_FILE, None)?.settle(fs);
        }
        self.settle(fs)
    }

    fn settle(self, fs: &dyn Fs) -> io::Result<Catalogue> {
        card::replace_with(fs, &self.part, GAMES_INDEX_FILE)?;
        Ok(Catalogue { head: self.head })
    }

    /// Drops an index whose table was not kept.
    pub(super) fn discard(self, fs: &dyn Fs) {
        card::discard(fs, &self.part);
    }
}

/// Reads the table once and writes its index beside it.
pub fn build(fs: &dyn Fs) -> io::Result<Catalogue> {
    rebuild(fs, None)
}

/// As `build`, ended early once `job` is cancelled.
pub(super) fn rebuild(fs: &dyn Fs, job: Option<&Transfer>) -> io::Result<Catalogue> {
    let _building = alone();
    make(fs, GAMES_FILE, job)?.settle(fs)
}

/// Reads the table at `path` once and writes its index.
pub(super) fn make(fs: &dyn Fs, path: &str, job: Option<&Transfer>) -> io::Result<Made> {
    let table = Stamp::of(fs, path)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    if table.size > TABLE_MAX_BYTES {
        return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
    }
    let is_cancelled = || job.is_some_and(Transfer::is_cancelled);
    let going = || if is_cancelled() { Err(Failure::Cancelled.io(io::ErrorKind::Interrupted)) } else { Ok(()) };
    let mut file = fs.open(path)?;
    let mut sha256 = Sha256::new();
    let mut gathered = Gathered::default();
    let tally = scan::rows(
        file.as_mut(),
        &mut vec![0; CHUNK_BYTES],
        |bytes| sha256.update(bytes),
        |placed| going().and_then(|()| gathered.add(&placed)),
    )?;
    drop(file);
    if Stamp::of(fs, path)? != Some(table) {
        return Err(changed());
    }
    let (orders, keyed) = gathered.orders();
    let editions = gathered.editions();
    going()?;
    let head = Head {
        table,
        sha256: sha256.finalize().into(),
        rows: tally.rows,
        skipped: tally.skipped,
        texts: gathered.texts.len() as u32,
        keyed,
        columns: tally.columns,
    };
    let start = head.to_bytes();
    let [name, publisher, released] = &orders;
    let mut pieces: Vec<&[u8]> =
        vec![&start, &gathered.facts, &gathered.places, name, publisher, released, &editions, &gathered.texts];
    let mut sum = crc32fast::Hasher::new();
    pieces.iter().for_each(|piece| sum.update(piece));
    let sum = sum.finalize().to_le_bytes();
    pieces.push(&sum);
    card::ensure_dirs(fs, dirs::APP)?;
    let part = card::write_part(fs, GAMES_INDEX_FILE, &pieces).inspect_err(|_| {
        card::discard(fs, &card::part_path(GAMES_INDEX_FILE));
    })?;
    Ok(Made { part, head })
}
