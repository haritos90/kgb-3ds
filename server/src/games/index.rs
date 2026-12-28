//! The index file: facts, places, orders, groups and texts.

use std::io;

use lang::search::FOLD_GROWTH;

use super::row::{COLUMNS_BYTES, Columns};
use super::scan::Span;
use super::{CHUNK_BYTES, Found, LINE_MAX_BYTES, ROWS_MAX, SortKey};
use crate::card::{metadata, read_exact_at};
use crate::failure::Failure;
use crate::platform::{FileRead, Fs};
use crate::storage::{GAMES_FILE, GAMES_INDEX_FILE};

/// Opens the file; moves with its layout, fold and orders.
const MAGIC: [u8; 4] = *b"KGG5";
/// Bytes before the first section.
pub(super) const HEAD_BYTES: usize = 4 + 8 + 8 + 32 + 3 * 4 + 3 * 4 + COLUMNS_BYTES;
/// A row's packed genres, platform, kind and region.
pub(super) const FACTS_BYTES: usize = 4;
/// Where the first section, the rows' facts, starts.
pub(super) const FACTS_AT: u64 = HEAD_BYTES as u64;
/// A row's title ID, line offset and line length.
pub(super) const PLACE_BYTES: usize = 8 + 4 + 2;
/// A row number in one sort order.
pub(super) const RANK_BYTES: usize = 2;
/// A row in game order, a game's start, its region.
pub(super) const EDITION_BYTES: usize = 2 + 1;
/// Bytes per row besides its texts.
pub(super) const INDEX_ROW_BYTES: usize = FACTS_BYTES + PLACE_BYTES + SortKey::ALL.len() * RANK_BYTES + EDITION_BYTES;
/// The longest line of the texts section, folded and separated.
pub(super) const TEXTS_LINE_MAX_BYTES: usize = FOLD_GROWTH * LINE_MAX_BYTES;
/// Ends the file: the CRC-32 of all before it.
pub(super) const SUM_BYTES: usize = 4;
/// Largest index kept in memory while search keys are open.
pub const LOAD_MAX_BYTES: usize = 4 << 20;

/// The error for a table changed under its reader.
pub(super) fn changed() -> io::Error {
    Failure::FileChanged.io(io::ErrorKind::InvalidData)
}

/// The table's size and change time, which mark it fresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) size: u64,
    /// Zero when the card does not say.
    pub(super) mtime: u64,
}

impl Stamp {
    /// The kept table's stamp; none without a table file.
    pub(super) fn of_table(fs: &dyn Fs) -> io::Result<Option<Stamp>> {
        Stamp::of(fs, GAMES_FILE)
    }

    /// The stamp of the table at `path`, if any.
    pub(super) fn of(fs: &dyn Fs, path: &str) -> io::Result<Option<Stamp>> {
        let entry = metadata(fs, path)?.filter(|entry| !entry.is_folder);
        Ok(entry.map(|entry| Stamp { size: entry.size, mtime: entry.mtime.unwrap_or(0) }))
    }
}

/// Rows with a value to sort by, per order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Keyed {
    pub(super) name: u32,
    pub(super) publisher: u32,
    pub(super) released: u32,
}

impl Keyed {
    pub(super) fn of(self, key: SortKey) -> usize {
        let count = match key {
            SortKey::Name => self.name,
            SortKey::Publisher => self.publisher,
            SortKey::Released => self.released,
        };
        count as usize
    }
}

/// The start of the index file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Head {
    pub(super) table: Stamp,
    pub(super) sha256: [u8; 32],
    pub(super) rows: u32,
    pub(super) skipped: u32,
    /// Bytes of the texts section.
    pub(super) texts: u32,
    pub(super) keyed: Keyed,
    pub(super) columns: Columns,
}

/// The next `N` bytes of `rest`, which moves on.
fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (taken, left) = rest.split_first_chunk::<N>()?;
    *rest = left;
    Some(*taken)
}

impl Head {
    pub(super) fn to_bytes(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEAD_BYTES);
        bytes.extend(MAGIC);
        bytes.extend(self.table.size.to_le_bytes());
        bytes.extend(self.table.mtime.to_le_bytes());
        bytes.extend(self.sha256);
        let Keyed { name, publisher, released } = self.keyed;
        let counts = [self.rows, self.skipped, self.texts, name, publisher, released];
        counts.iter().for_each(|count| bytes.extend(count.to_le_bytes()));
        bytes.extend(self.columns.to_bytes());
        bytes
    }

    fn of_bytes(mut rest: &[u8]) -> Option<Head> {
        let rest = &mut rest;
        if take::<4>(rest)? != MAGIC {
            return None;
        }
        let table = Stamp { size: u64::from_le_bytes(take(rest)?), mtime: u64::from_le_bytes(take(rest)?) };
        let sha256 = take(rest)?;
        let mut count = || take(rest).map(u32::from_le_bytes);
        let (rows, skipped, texts) = (count()?, count()?, count()?);
        let keyed = Keyed { name: count()?, publisher: count()?, released: count()? };
        let columns = Columns::of_bytes(take(rest)?)?;
        let is_sane = [keyed.name, keyed.publisher, keyed.released].iter().all(|keyed| *keyed <= rows);
        // Every reader counts rows in 16 bits.
        (is_sane && rows as usize <= ROWS_MAX).then_some(Head { table, sha256, rows, skipped, texts, keyed, columns })
    }

    /// The head `file` starts with; none when cut or foreign.
    fn read(file: &mut dyn FileRead) -> io::Result<Option<Head>> {
        let mut bytes = [0; HEAD_BYTES];
        match read_exact_at(file, 0, &mut bytes) {
            Ok(()) => Ok(Head::of_bytes(&bytes).filter(|head| head.file_bytes() == file.size())),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn rows(self) -> usize {
        self.rows as usize
    }

    /// Where sections of so many bytes a row end.
    fn past(self, row_bytes: usize) -> u64 {
        FACTS_AT + u64::from(self.rows) * row_bytes as u64
    }

    pub(super) fn places_at(self) -> u64 {
        self.past(FACTS_BYTES)
    }

    pub(super) fn order_at(self, key: SortKey) -> u64 {
        self.past(FACTS_BYTES + PLACE_BYTES + key as usize * RANK_BYTES)
    }

    /// Where the editions, game by game, start.
    pub(super) fn editions_at(self) -> u64 {
        self.past(FACTS_BYTES + PLACE_BYTES + SortKey::ALL.len() * RANK_BYTES)
    }

    /// The folded names and publishers, a line per row.
    pub(super) fn texts(self) -> Span {
        let start = self.past(INDEX_ROW_BYTES);
        Span { start, end: start + u64::from(self.texts), longest: TEXTS_LINE_MAX_BYTES }
    }

    /// Where the sum of all before it lies.
    fn sum_at(self) -> u64 {
        self.texts().end
    }

    /// The size the whole file must have.
    fn file_bytes(self) -> u64 {
        self.sum_at() + SUM_BYTES as u64
    }
}

/// Where a row's line sits in the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) id: u64,
    pub(super) at: u32,
    pub(super) length: u16,
}

impl Place {
    pub(super) fn to_bytes(self) -> [u8; PLACE_BYTES] {
        let mut bytes = [0; PLACE_BYTES];
        bytes[..8].copy_from_slice(&self.id.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.at.to_le_bytes());
        bytes[12..].copy_from_slice(&self.length.to_le_bytes());
        bytes
    }

    pub(super) fn of_bytes(mut rest: &[u8]) -> Option<Place> {
        let rest = &mut rest;
        let id = u64::from_le_bytes(take(rest)?);
        Some(Place { id, at: u32::from_le_bytes(take(rest)?), length: u16::from_le_bytes(take(rest)?) })
    }
}

/// A row among its game's regional copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Edition {
    pub(super) row: u16,
    /// The first of its game.
    pub(super) is_first: bool,
    /// The region's number in packed facts.
    pub(super) region: u8,
}

impl Edition {
    pub(super) fn to_bytes(self) -> [u8; EDITION_BYTES] {
        let [low, high] = self.row.to_le_bytes();
        [low, high, u8::from(self.is_first) | self.region << 1]
    }

    pub(super) fn of_bytes(record: &[u8]) -> Option<Edition> {
        let [low, high, flags] = <[u8; EDITION_BYTES]>::try_from(record).ok()?;
        Some(Edition { row: u16::from_le_bytes([low, high]), is_first: flags & 1 != 0, region: flags >> 1 })
    }
}

/// Bytes `at..at + length` of `file`, chunk by chunk.
fn stream(
    file: &mut Source<'_>,
    at: u64,
    length: u64,
    chunk: &mut [u8],
    mut each: impl FnMut(u64, &[u8]),
) -> io::Result<()> {
    let (mut done, most) = (0, chunk.len() as u64);
    while done < length {
        let bytes = &mut chunk[..(length - done).min(most) as usize];
        file.read_exact(at + done, bytes)?;
        each(done, bytes);
        done += bytes.len() as u64;
    }
    Ok(())
}

/// Each `width`-byte record of a section, numbered from 0.
pub(super) fn section(
    file: &mut Source<'_>,
    at: u64,
    count: usize,
    width: usize,
    chunk: &mut [u8],
    mut each: impl FnMut(usize, &[u8]),
) -> io::Result<()> {
    let whole = chunk.len() / width * width;
    stream(file, at, count as u64 * width as u64, &mut chunk[..whole], |done, bytes| {
        let first = done as usize / width;
        bytes.chunks_exact(width).enumerate().for_each(|(offset, record)| each(first + offset, record));
    })
}

/// An open index, fresh for the table when opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Catalogue {
    pub(super) head: Head,
}

impl Catalogue {
    /// The rows a query may find.
    pub fn rows(&self) -> usize {
        self.head.rows()
    }

    /// Rows that could not be read, or past `ROWS_MAX`.
    pub fn skipped(&self) -> usize {
        self.head.skipped as usize
    }

    /// Whether the table has product codes, and so regions.
    pub fn has_products(&self) -> bool {
        self.head.columns.has_product()
    }

    /// The SHA-256 of the table it indexes.
    pub fn sha256(&self) -> [u8; 32] {
        self.head.sha256
    }

    /// The index file; `changed` once either file is another.
    pub(super) fn open(&self, fs: &dyn Fs) -> io::Result<Box<dyn FileRead>> {
        self.fresh_index(fs)?.ok_or_else(changed)
    }

    /// Whether the card still holds what this was opened from.
    pub fn is_fresh(&self, fs: &dyn Fs) -> io::Result<bool> {
        Ok(self.fresh_index(fs)?.is_some())
    }

    /// The index file; none when either file changed or went.
    fn fresh_index(&self, fs: &dyn Fs) -> io::Result<Option<Box<dyn FileRead>>> {
        if Stamp::of_table(fs)? != Some(self.head.table) {
            return Ok(None);
        }
        let mut file = match fs.open(GAMES_INDEX_FILE) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            opened => opened?,
        };
        Ok((Head::read(file.as_mut())? == Some(self.head)).then_some(file))
    }

    /// Reads the whole index into memory, up to `LOAD_MAX_BYTES`.
    pub fn load(&self, fs: &dyn Fs) -> io::Result<Loaded> {
        self.load_within(fs, LOAD_MAX_BYTES)
    }

    /// Reads the whole index into memory, up to `limit` bytes.
    pub fn load_within(&self, fs: &dyn Fs, limit: usize) -> io::Result<Loaded> {
        let total = usize::try_from(self.head.file_bytes())
            .ok()
            .filter(|size| *size <= limit)
            .ok_or_else(|| io::Error::from(io::ErrorKind::OutOfMemory))?;
        let mut file = self.open(fs)?;
        let mut bytes = reserve_bytes(total)?;
        bytes.extend_from_slice(&self.head.to_bytes());
        bytes.resize(total, 0);
        let mut done = HEAD_BYTES;
        let mut end = CHUNK_BYTES.min(total);
        while done < total {
            read_exact_at(file.as_mut(), done as u64, &mut bytes[done..end])?;
            done = end;
            end = done.saturating_add(CHUNK_BYTES).min(total);
        }
        let sum_at = self.head.sum_at() as usize;
        let stored = bytes.get(sum_at..sum_at + SUM_BYTES).and_then(|tail| <[u8; SUM_BYTES]>::try_from(tail).ok());
        let is_sound = stored.is_some_and(|stored| crc32fast::hash(&bytes[..sum_at]) == u32::from_le_bytes(stored));
        if is_sound { Ok(Loaded { catalogue: *self, bytes }) } else { Err(changed()) }
    }
}

/// Fallible exact allocation for the in-memory index buffer.
pub(super) fn reserve_bytes(size: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    Ok(bytes)
}

/// The whole index file kept in memory while searching.
#[derive(Debug)]
pub struct Loaded {
    catalogue: Catalogue,
    bytes: Vec<u8>,
}

/// Where index bytes are read from: card file or memory.
pub(super) enum Source<'a> {
    File(&'a mut dyn FileRead),
    Bytes(&'a [u8]),
}

impl Source<'_> {
    pub(super) fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Source::File(file) => file.read_at(offset, buffer),
            Source::Bytes(bytes) => {
                let at = usize::try_from(offset).unwrap_or(bytes.len()).min(bytes.len());
                let take = buffer.len().min(bytes.len() - at);
                buffer[..take].copy_from_slice(&bytes[at..at + take]);
                Ok(take)
            }
        }
    }

    pub(super) fn read_exact(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        match self {
            Source::File(file) => read_exact_at(*file, offset, buffer),
            Source::Bytes(bytes) => {
                let at = usize::try_from(offset).ok().filter(|at| *at <= bytes.len());
                let slice = at.and_then(|at| bytes.get(at..at.checked_add(buffer.len())?));
                let Some(slice) = slice else { return Err(io::ErrorKind::UnexpectedEof.into()) };
                buffer.copy_from_slice(slice);
                Ok(())
            }
        }
    }
}

impl Loaded {
    pub fn catalogue(&self) -> Catalogue {
        self.catalogue
    }

    /// The heap bytes held besides its own size.
    pub fn bytes(&self) -> usize {
        self.bytes.capacity()
    }

    /// Whether the card's table still matches what this indexes.
    pub fn is_table_fresh(&self, fs: &dyn Fs) -> io::Result<bool> {
        Ok(Stamp::of_table(fs)? == Some(self.catalogue.head.table))
    }

    pub(super) fn source(&self) -> Source<'_> {
        Source::Bytes(&self.bytes)
    }
}

/// What the card holds; a bad index counts as none.
pub fn find(fs: &dyn Fs) -> io::Result<Found> {
    found(fs, is_whole)
}

/// As `find`, by the index's first bytes alone.
pub fn glance(fs: &dyn Fs) -> io::Result<Found> {
    found(fs, |_, _| Ok(true))
}

/// What the card holds, once `is_sound` takes the index.
fn found(fs: &dyn Fs, is_sound: fn(&mut dyn FileRead, Head) -> io::Result<bool>) -> io::Result<Found> {
    let Some(table) = Stamp::of_table(fs)? else { return Ok(Found::NoTable) };
    let read = || -> io::Result<Option<Head>> {
        let mut file = fs.open(GAMES_INDEX_FILE)?;
        let Some(head) = Head::read(file.as_mut())?.filter(|head| head.table == table) else { return Ok(None) };
        Ok(is_sound(file.as_mut(), head)?.then_some(head))
    };
    match read() {
        Ok(found) => Ok(found.map_or(Found::Unindexed, |head| Found::Ready(Catalogue { head }))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Found::Unindexed),
        Err(error) => Err(error),
    }
}

/// Whether the index ends in the sum of its bytes.
fn is_whole(file: &mut dyn FileRead, head: Head) -> io::Result<bool> {
    let mut sum = crc32fast::Hasher::new();
    stream(&mut Source::File(file), 0, head.sum_at(), &mut vec![0; CHUNK_BYTES], |_, bytes| sum.update(bytes))?;
    let mut stored = [0; SUM_BYTES];
    read_exact_at(file, head.sum_at(), &mut stored)?;
    Ok(sum.finalize() == u32::from_le_bytes(stored))
}
