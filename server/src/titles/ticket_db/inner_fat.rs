//! The database's BDRI file system: finds and reads files.

use crate::failure::Failure;
use std::io;

use crate::bytes::{u32_le, u64_le};
use crate::card::read_exact_at;
use crate::platform::FileRead;
use crate::titles::ticket_db::{Part, unreadable};

const MAGIC: &[u8] = b"BDRI";
const VERSION: u32 = 0x30000;
const VERSION_AT: usize = 0x04;
const HEADER_BYTES: usize = 0x88;
const BLOCK_BYTES_AT: usize = 0x24;
const BUCKETS_AT: usize = 0x38;
const BUCKET_COUNT_AT: usize = 0x40;
const FAT_AT: usize = 0x48;
const FAT_COUNT_AT: usize = 0x50;
const DATA_AT: usize = 0x58;
const DATA_BLOCKS_AT: usize = 0x60;
/// The file entry table's first data block and room.
const ENTRIES_BLOCK_AT: usize = 0x78;
const ENTRY_COUNT_AT: usize = 0x80;
/// A file entry: key, blocks, next entry in its bucket.
const ENTRY_BYTES: usize = 0x2C;
const PARENT_AT: usize = 0x00;
const ID_AT: usize = 0x04;
const FIRST_BLOCK_AT: usize = 0x14;
const SIZE_AT: usize = 0x18;
const NEXT_IN_BUCKET_AT: usize = 0x28;
/// The root folder's entry, which holds every file.
const ROOT_FOLDER: u32 = 1;
const HASH_SEED: u32 = 0x12345678;
const BUCKET_BYTES: u64 = 4;
/// A FAT entry: a backward half, then a forward half.
const FAT_ENTRY_BYTES: u64 = 8;
const FORWARD_AT: u64 = 4;
/// FAT half: top bit flags, the rest indexes.
const FAT_FLAG: u32 = 1 << 31;

/// The hash that picks a file's bucket.
pub(super) fn key_hash(parent: u32, id: u64) -> u32 {
    [parent, id as u32, (id >> 32) as u32].into_iter().fold(HASH_SEED, |hash, word| hash.rotate_right(1) ^ word)
}

/// Where the parts are, from the start of the image.
#[derive(Clone, Copy)]
struct Layout {
    buckets_at: u64,
    bucket_count: u32,
    fat_at: u64,
    fat_count: u32,
    data_at: u64,
    data_blocks: u32,
    block_bytes: u64,
    entries_at: u64,
    entry_count: u32,
}

impl Layout {
    /// From `header` at `base`; none if a part overruns.
    fn parse(header: &[u8], base: u64, image_bytes: u64) -> Option<Layout> {
        let offset = |field| u64_le(header, field).and_then(|at| at.checked_add(base));
        let block_bytes = u64::from(u32_le(header, BLOCK_BYTES_AT)?);
        let data_at = offset(DATA_AT)?;
        let layout = Layout {
            buckets_at: offset(BUCKETS_AT)?,
            bucket_count: u32_le(header, BUCKET_COUNT_AT)?,
            fat_at: offset(FAT_AT)?,
            fat_count: u32_le(header, FAT_COUNT_AT)?,
            data_at,
            data_blocks: u32_le(header, DATA_BLOCKS_AT)?,
            block_bytes,
            entries_at: data_at.checked_add(u64::from(u32_le(header, ENTRIES_BLOCK_AT)?) * block_bytes)?,
            entry_count: u32_le(header, ENTRY_COUNT_AT)?,
        };
        let fits = |at: u64, count: u32, bytes: u64| {
            at.checked_add(u64::from(count) * bytes).is_some_and(|end| end <= image_bytes)
        };
        let is_whole = layout.bucket_count > 0
            && block_bytes > 0
            && fits(layout.buckets_at, layout.bucket_count, BUCKET_BYTES)
            && fits(layout.fat_at, layout.fat_count, FAT_ENTRY_BYTES)
            && fits(data_at, layout.data_blocks, block_bytes)
            && fits(layout.entries_at, layout.entry_count, ENTRY_BYTES as u64);
        is_whole.then_some(layout)
    }
}

/// A file's first block and length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    first_block: u32,
    bytes: u64,
}

impl Stored {
    pub fn bytes(self) -> u64 {
        self.bytes
    }
}

/// One file entry.
struct Entry {
    parent: u32,
    id: u64,
    stored: Stored,
    next_in_bucket: u32,
}

impl Entry {
    fn parse(bytes: &[u8]) -> Option<Entry> {
        Some(Entry {
            parent: u32_le(bytes, PARENT_AT)?,
            id: u64_le(bytes, ID_AT)?,
            stored: Stored { first_block: u32_le(bytes, FIRST_BLOCK_AT)?, bytes: u64_le(bytes, SIZE_AT)? },
            next_in_bucket: u32_le(bytes, NEXT_IN_BUCKET_AT)?,
        })
    }
}

/// Blocks `first..=last` by FAT index, and the next run.
struct Node {
    first: u32,
    last: u32,
    next: u32,
}

/// A BDRI file system inside `image`.
pub struct InnerFat<F> {
    image: F,
    layout: Layout,
}

impl<F: FileRead> InnerFat<F> {
    /// The file system whose header is `base` bytes into `image`.
    pub fn open(mut image: F, base: u64) -> io::Result<InnerFat<F>> {
        let mut header = [0u8; HEADER_BYTES];
        read_exact_at(&mut image, base, &mut header)?;
        let is_bdri = header.starts_with(MAGIC) && u32_le(&header, VERSION_AT) == Some(VERSION);
        let layout = is_bdri.then(|| Layout::parse(&header, base, image.size())).flatten();
        Ok(InnerFat { layout: layout.ok_or_else(|| unreadable(Part::Bdri))?, image })
    }

    /// The root folder's file `id`.
    pub fn find(&mut self, id: u64) -> io::Result<Stored> {
        let bucket = u64::from(key_hash(ROOT_FOLDER, id) % self.layout.bucket_count);
        let mut index = self.word(self.layout.buckets_at + bucket * BUCKET_BYTES)?;
        for _ in 0..self.layout.entry_count {
            if index == 0 {
                return Err(Failure::NotFound.io(io::ErrorKind::NotFound));
            }
            let entry = self.entry(index)?;
            if entry.parent == ROOT_FOLDER && entry.id == id {
                let fits = entry.stored.bytes <= u64::from(self.layout.data_blocks) * self.layout.block_bytes;
                return fits.then_some(entry.stored).ok_or_else(|| unreadable(Part::Bdri));
            }
            index = entry.next_in_bucket;
        }
        Err(unreadable(Part::Bdri))
    }

    /// Fills `buffer` from `file`, `offset` bytes in.
    pub fn read(&mut self, file: Stored, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        if offset.checked_add(buffer.len() as u64).is_none_or(|end| end > file.bytes) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let (mut head, mut node_at, mut done) = (file.first_block.saturating_add(1), 0, 0);
        // Ends: runs add a block each; the file fits.
        while done < buffer.len() {
            let node = self.node(head)?;
            let node_end = node_at + u64::from(node.last - node.first + 1) * self.layout.block_bytes;
            let at = offset + done as u64;
            if at < node_end {
                let left = buffer.len() - done;
                let piece = usize::try_from(node_end - at).map_or(left, |inside| inside.min(left));
                let from = self.layout.data_at + u64::from(node.first - 1) * self.layout.block_bytes + (at - node_at);
                read_exact_at(&mut self.image, from, &mut buffer[done..done + piece])?;
                done += piece;
            }
            (head, node_at) = (node.next, node_end);
        }
        Ok(())
    }

    fn entry(&mut self, index: u32) -> io::Result<Entry> {
        if index >= self.layout.entry_count {
            return Err(unreadable(Part::Bdri));
        }
        let mut bytes = [0u8; ENTRY_BYTES];
        read_exact_at(&mut self.image, self.layout.entries_at + u64::from(index) * ENTRY_BYTES as u64, &mut bytes)?;
        Entry::parse(&bytes).ok_or_else(|| unreadable(Part::Bdri))
    }

    /// The run of blocks that starts at FAT entry `head`.
    fn node(&mut self, head: u32) -> io::Result<Node> {
        let forward = self.forward(head)?;
        let last = if forward & FAT_FLAG == 0 { head } else { self.forward(head + 1)? & !FAT_FLAG };
        let is_whole = head > 0 && last >= head && last <= self.layout.data_blocks;
        let node = Node { first: head, last, next: forward & !FAT_FLAG };
        is_whole.then_some(node).ok_or_else(|| unreadable(Part::Bdri))
    }

    /// FAT entry `index`'s forward half.
    fn forward(&mut self, index: u32) -> io::Result<u32> {
        if index >= self.layout.fat_count {
            return Err(unreadable(Part::Bdri));
        }
        self.word(self.layout.fat_at + u64::from(index) * FAT_ENTRY_BYTES + FORWARD_AT)
    }

    fn word(&mut self, at: u64) -> io::Result<u32> {
        let mut bytes = [0u8; size_of::<u32>()];
        read_exact_at(&mut self.image, at, &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }
}
