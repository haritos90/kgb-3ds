//! Reads a file inside a save's container, and writes nothing.

use std::fmt;
use std::io;

use sha2::{Digest, Sha256};

use crate::bytes::{c_str, u32_le, u64_le};
use crate::card::read_exact_at;
use crate::platform::FileRead;

/// Where the header starts, after its signature.
const HEAD_AT: u64 = 0x100;
const HEAD_BYTES: usize = 0x100;
const HEAD_MAGIC: &[u8] = b"DISA\0\0\x04\0\x01\0\0\0";
const TABLE_MAGIC: &[u8] = b"DIFI\0\0\x01\0";
const HASHES_MAGIC: &[u8] = b"IVFC\0\0\x02\0";
const COPIES_MAGIC: &[u8] = b"DPFS\0\0\x01\0";
const FILES_MAGIC: &[u8] = b"SAVE\0\0\x04\0";
/// The largest container, table and bitmap taken into memory.
const CONTAINER_MOST: u64 = 16 << 20;
const TABLE_MOST: u64 = 0x1000;
const BITMAP_MOST: u64 = 0x1000;
/// The largest block, by its power of two.
const BLOCK_LOG_MOST: u32 = 16;
const LEVEL_BYTES: usize = 0x18;
const HASH_BYTES: usize = 32;
/// A file's entry; the first holds the table's counts.
const ENTRY_BYTES: usize = 0x30;
const ENTRIES_MOST: u64 = 0x1000;
/// The bits of a chain's link beside its number.
const LINK_FLAG: u32 = 1 << 31;

/// What the log names as unread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Level,
    Bitmap,
    Copy,
    Size,
    Header,
    Entry,
    Partition,
    HashTree,
    CopyTree,
    Data,
    Table,
    Hashes,
    Files,
    FileBlock,
    FilePlaces,
    FileTable,
    Chain,
    File,
    FileSize,
    NoFile,
    Region,
    Save,
    ListSize,
}

/// Why nothing could be told.
#[derive(Debug)]
pub enum Unread {
    /// The file system would not give it.
    Closed(io::Error),
    /// Another format, or a damaged one.
    Format(Part),
    /// A block does not match its hash.
    Hash(Part),
}

impl fmt::Display for Unread {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unread::Closed(error) => write!(formatter, "closed {error}"),
            Unread::Format(part) => write!(formatter, "format {part:?}"),
            Unread::Hash(part) => write!(formatter, "hash {part:?}"),
        }
    }
}

type Result<T> = std::result::Result<T, Unread>;

/// `value`, or `part` is of another format.
fn known<T>(value: Option<T>, part: Part) -> Result<T> {
    value.ok_or(Unread::Format(part))
}

/// A stretch of bytes.
#[derive(Clone, Copy, Debug)]
struct Span {
    at: u64,
    size: u64,
}

impl Span {
    /// The one named at `at`; it ends by `most`.
    fn of(bytes: &[u8], at: usize, most: u64) -> Option<Span> {
        let span = Span { at: u64_le(bytes, at)?, size: u64_le(bytes, at + 8)? };
        (span.at.checked_add(span.size)? <= most).then_some(span)
    }

    fn within(self, bytes: &[u8]) -> Option<&[u8]> {
        bytes.get(usize::try_from(self.at).ok()?..usize::try_from(self.at + self.size).ok()?)
    }
}

/// One level of a tree, and its blocks' size.
#[derive(Clone, Copy, Debug)]
struct Level {
    span: Span,
    block: u64,
}

impl Level {
    /// Level `index` of those that start at `first`.
    fn of(table: &[u8], first: usize, index: usize, most: u64) -> Option<Level> {
        let at = first + index * LEVEL_BYTES;
        let log = u32_le(table, at + 16).filter(|log| *log <= BLOCK_LOG_MOST)?;
        Some(Level { span: Span::of(table, at, most)?, block: 1 << log })
    }
}

/// Which copy of block `index` is current.
fn chosen(bitmap: &[u8], index: u64) -> Option<u64> {
    let word = u32_le(bitmap, usize::try_from(index / 32 * 4).ok()?)?;
    Some(u64::from(word >> (31 - index % 32) & 1))
}

/// The data: of each block's two copies, the current one.
struct Data<'a> {
    file: &'a mut dyn FileRead,
    /// What holds every level.
    part: Span,
    /// The level kept twice, and which copies count.
    copies: Level,
    choice: Vec<u8>,
    /// The hashes of `content`'s blocks, inside `copies`.
    hashes: Level,
    content: Level,
    /// Where the data stands when it is not inside `copies`.
    outside: Option<u64>,
    /// The last block read, and its number.
    block: Vec<u8>,
    held: Option<u64>,
}

/// Fills `buffer` from `at` of the current copies of `level`.
fn read_copies(
    file: &mut dyn FileRead,
    part: Span,
    (level, choice): (Level, &[u8]),
    mut at: u64,
    mut buffer: &mut [u8],
) -> Result<()> {
    let end = at.checked_add(buffer.len() as u64);
    known(end.filter(|end| *end <= level.span.size), Part::Level)?;
    while !buffer.is_empty() {
        let left = level.block - at % level.block;
        let (now, rest) = buffer.split_at_mut(buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX)));
        let copy = level.span.at + known(chosen(choice, at / level.block), Part::Bitmap)? * level.span.size;
        known((copy + at + now.len() as u64 <= part.size).then_some(()), Part::Copy)?;
        read_exact_at(file, part.at + copy + at, now).map_err(Unread::Closed)?;
        at += now.len() as u64;
        buffer = rest;
    }
    Ok(())
}

impl<'a> Data<'a> {
    fn open(file: &'a mut dyn FileRead) -> Result<Data<'a>> {
        let whole = file.size();
        known((whole <= CONTAINER_MOST).then_some(()), Part::Size)?;
        let mut head = vec![0; HEAD_BYTES];
        read_exact_at(file, HEAD_AT, &mut head).map_err(Unread::Closed)?;
        known(head.starts_with(HEAD_MAGIC).then_some(()), Part::Header)?;
        let table = Self::table(file, &head, whole)?;
        let entry = known(Span::of(&head, 0x28, table.len() as u64).and_then(|span| span.within(&table)), Part::Entry)?;
        known(entry.starts_with(TABLE_MAGIC).then_some(()), Part::Entry)?;
        let part = known(Span::of(&head, 0x48, whole), Part::Partition)?;
        let within = |at| Span::of(entry, at, entry.len() as u64).and_then(|span| span.within(entry));
        let hashed = known(within(0x8).filter(|tree| tree.starts_with(HASHES_MAGIC)), Part::HashTree)?;
        let twice = known(within(0x18).filter(|tree| tree.starts_with(COPIES_MAGIC)), Part::CopyTree)?;
        let (is_outside, selector) = known(entry.get(0x38).zip(entry.get(0x39)), Part::Entry)?;

        let level = |index| Level::of(twice, 0x8, index, part.size);
        let ((first, second), copies) = known(level(0).zip(level(1)).zip(level(2)), Part::CopyTree)?;
        known((first.span.size.max(second.span.size) <= BITMAP_MOST && *selector <= 1).then_some(()), Part::Bitmap)?;
        let at = first.span.at + u64::from(*selector) * first.span.size;
        known((at + first.span.size <= part.size).then_some(()), Part::Bitmap)?;
        let mut choice = vec![0; first.span.size as usize];
        read_exact_at(file, part.at + at, &mut choice).map_err(Unread::Closed)?;
        let mut current = vec![0; second.span.size as usize];
        read_copies(file, part, (second, &choice), 0, &mut current)?;

        let hashes = known(Level::of(hashed, 0x10, 2, copies.span.size), Part::HashTree)?;
        let outside = if *is_outside == 0 { None } else { Some(known(u64_le(entry, 0x3C), Part::Entry)?) };
        let content =
            known(Level::of(hashed, 0x10, 3, outside.map_or(copies.span.size, |_| part.size)), Part::HashTree)?;
        let is_in = |at: u64| at.checked_add(content.span.size).is_some_and(|end| end <= part.size);
        known(outside.is_none_or(is_in).then_some(()), Part::Data)?;
        Ok(Data { file, part, copies, choice: current, hashes, content, outside, block: Vec::new(), held: None })
    }

    /// The table of the header's hash; the other is older.
    fn table(file: &mut dyn FileRead, head: &[u8], whole: u64) -> Result<Vec<u8>> {
        let size = known(u64_le(head, 0x20).filter(|size| *size <= TABLE_MOST), Part::Table)?;
        let mut table = vec![0; size as usize];
        for at in [0x10, 0x18] {
            let at = known(u64_le(head, at).filter(|at| *at <= whole), Part::Table)?;
            read_exact_at(file, at, &mut table).map_err(Unread::Closed)?;
            if head.get(0x6C..0x6C + HASH_BYTES) == Some(&Sha256::digest(&table)[..]) {
                return Ok(table);
            }
        }
        Err(Unread::Hash(Part::Table))
    }

    /// Holds block `index` of the data, once its hash agrees.
    fn hold(&mut self, index: u64) -> Result<()> {
        if self.held == Some(index) {
            return Ok(());
        }
        self.held = None;
        let Level { span, block } = self.content;
        let at = index * block;
        let length = known(span.size.checked_sub(at).filter(|left| *left > 0), Part::Data)?.min(block);
        self.block.clear();
        self.block.resize(block as usize, 0);
        let into = &mut self.block[..length as usize];
        match self.outside {
            Some(outside) => read_exact_at(self.file, self.part.at + outside + at, into).map_err(Unread::Closed)?,
            None => read_copies(self.file, self.part, (self.copies, &self.choice), span.at + at, into)?,
        }
        let mut hash = [0; HASH_BYTES];
        let place = index * HASH_BYTES as u64;
        known((place + HASH_BYTES as u64 <= self.hashes.span.size).then_some(()), Part::Hashes)?;
        let at = self.hashes.span.at + place;
        read_copies(self.file, self.part, (self.copies, &self.choice), at, &mut hash)?;
        if Sha256::digest(&self.block)[..] != hash {
            return Err(Unread::Hash(Part::Data));
        }
        self.held = Some(index);
        Ok(())
    }

    /// Fills `buffer` from `at` of the data.
    fn read(&mut self, mut at: u64, mut buffer: &mut [u8]) -> Result<()> {
        while !buffer.is_empty() {
            self.hold(at / self.content.block)?;
            let held = &self.block[(at % self.content.block) as usize..];
            let length = buffer.len().min(held.len());
            let (now, rest) = buffer.split_at_mut(length);
            now.copy_from_slice(&held[..length]);
            at = known(at.checked_add(length as u64).filter(|at| *at <= self.content.span.size), Part::Data)?;
            buffer = rest;
        }
        Ok(())
    }
}

/// The small file system that the data is.
struct Files<'a> {
    data: Data<'a>,
    block: u64,
    /// Where its chains stand, and how many links they have.
    chains: u64,
    links: u64,
    /// Where its first block stands.
    first: u64,
}

impl<'a> Files<'a> {
    /// The files, and where their table stands with its entries.
    fn open(mut data: Data<'a>) -> Result<(Files<'a>, u64, u64)> {
        let mut head = vec![0; 0x88];
        data.read(0, &mut head)?;
        known(head.starts_with(FILES_MAGIC).then_some(()), Part::Files)?;
        let most = data.content.span.size;
        let at = known(u64_le(&head, 0x8).filter(|at| *at == 0x20), Part::Files)? as usize;
        let block = known(u32_le(&head, at + 0x4).filter(|block| block.is_power_of_two()), Part::FileBlock)?;
        let block = known(
            Some(u64::from(block)).filter(|block| (0x200..=1 << BLOCK_LOG_MOST).contains(block)),
            Part::FileBlock,
        )?;
        let place = |at| u64_le(&head, at).filter(|place| *place <= most);
        let number = |at| u32_le(&head, at).map(u64::from);
        let (chains, first) = known(place(at + 0x28).zip(place(at + 0x38)), Part::FilePlaces)?;
        let links = known(number(at + 0x30), Part::FilePlaces)?;
        let table = known(number(at + 0x58), Part::FileTable)?;
        let blocks = known(number(at + 0x5C), Part::FileTable)?;
        let entries = known(number(at + 0x60), Part::FileTable)?;
        let entries = entries.min(blocks * block / ENTRY_BYTES as u64 - u64::from(blocks > 0)).min(ENTRIES_MOST);
        Ok((Files { data, block, chains, links, first }, first + table * block, entries))
    }

    /// Link `index` of the chains: those before and after it.
    fn link(&mut self, index: u64) -> Result<(u32, u32)> {
        known((index <= self.links).then_some(()), Part::Chain)?;
        let mut bytes = [0; 8];
        self.data.read(self.chains + index * 8, &mut bytes)?;
        known(u32_le(&bytes, 0).zip(u32_le(&bytes, 4)), Part::Chain)
    }

    /// Fills `buffer` from the file that starts at block `first`.
    fn read(&mut self, first: u32, mut buffer: &mut [u8]) -> Result<()> {
        // Link 0 is none; link 1 is block 0.
        let mut link = u64::from(first) + 1;
        while !buffer.is_empty() {
            known((link > 0).then_some(()), Part::Chain)?;
            let (_, next) = self.link(link)?;
            // A run's second link names its last block.
            let last = if next & LINK_FLAG == 0 { link } else { u64::from(self.link(link + 1)?.1 & !LINK_FLAG) };
            let blocks = known((link..=self.links).contains(&last).then(|| last - link + 1), Part::Chain)?;
            let length = buffer.len().min(usize::try_from(blocks * self.block).unwrap_or(usize::MAX));
            let (now, rest) = buffer.split_at_mut(length);
            self.data.read(self.first + (link - 1) * self.block, now)?;
            buffer = rest;
            link = u64::from(next & !LINK_FLAG);
        }
        Ok(())
    }
}

/// The first `length` bytes of `name`, and its whole size.
pub fn read_file(file: &mut dyn FileRead, name: &str, length: usize) -> Result<(Vec<u8>, u64)> {
    let (mut files, table, entries) = Files::open(Data::open(file)?)?;
    let mut entry = [0; ENTRY_BYTES];
    for index in 1..=entries {
        files.data.read(table + index * ENTRY_BYTES as u64, &mut entry)?;
        if c_str(&entry[0x4..0x14]) != name.as_bytes() {
            continue;
        }
        let (first, size) = known(u32_le(&entry, 0x1C).zip(u64_le(&entry, 0x20)), Part::File)?;
        known((size >= length as u64).then_some(()), Part::FileSize)?;
        let mut bytes = vec![0; length];
        files.read(first, &mut bytes)?;
        return Ok((bytes, size));
    }
    Err(Unread::Format(Part::NoFile))
}

#[cfg(test)]
pub(crate) mod tests;
