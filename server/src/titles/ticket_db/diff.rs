//! A DIFF container's data, readable as one file.

use std::io;

use crate::bytes::{u32_le, u64_le};
use crate::card::read_exact_at;
use crate::platform::FileRead;
use crate::titles::ticket_db::{Part, unreadable};

/// The header, after a 0x100-byte signature.
const HEADER_AT: u64 = 0x100;
const HEADER_BYTES: usize = 0x34;
const SECONDARY_TABLE_AT: usize = 0x08;
const PRIMARY_TABLE_AT: usize = 0x10;
const PARTITION_AT: usize = 0x20;
const ACTIVE_TABLE_AT: usize = 0x30;
/// The active partition table starts with DIFI.
const DIFI_BYTES: usize = 0x44;
const IVFC_OFFSET_AT: usize = 0x08;
const DPFS_OFFSET_AT: usize = 0x18;
const EXTERNAL_DATA_AT: usize = 0x38;
const LEVEL1_COPY_AT: usize = 0x39;
/// DPFS levels 1 to 3: offset, size, log2 block size.
const DPFS_BYTES: usize = 0x50;
const DPFS_LEVELS_AT: usize = 0x08;
const DPFS_LEVEL_BYTES: usize = 0x18;
const LEVEL_SIZE_AT: usize = 0x08;
const LEVEL_SHIFT_AT: usize = 0x10;
/// IVFC level 4 is the data, inside DPFS level 3.
const IVFC_BYTES: usize = 0x68;
const DATA_LEVEL_AT: usize = 0x58;
/// Most bytes in one copy of level 1 or 2.
const BITMAP_BYTES_MAX: u64 = 0x10000;
const BLOCK_SHIFT_MAX: u32 = 20;
const BITS_PER_WORD: u64 = u32::BITS as u64;
const WORD_BYTES: usize = size_of::<u32>();

/// One DPFS level: two copies of `bytes`, back to back.
#[derive(Clone, Copy)]
struct Level {
    /// From the start of the file.
    at: u64,
    bytes: u64,
    block_shift: u32,
}

impl Level {
    /// Level `index` of `dpfs`; none when it leaves `file_bytes`.
    fn parse(dpfs: &[u8], index: usize, partition: u64, file_bytes: u64) -> Option<Level> {
        let field = DPFS_LEVELS_AT + index * DPFS_LEVEL_BYTES;
        let level = Level {
            at: partition.checked_add(u64_le(dpfs, field)?)?,
            bytes: u64_le(dpfs, field + LEVEL_SIZE_AT)?,
            block_shift: u32_le(dpfs, field + LEVEL_SHIFT_AT)?,
        };
        let end = level.bytes.checked_mul(2)?.checked_add(level.at)?;
        (end <= file_bytes && level.block_shift <= BLOCK_SHIFT_MAX).then_some(level)
    }

    fn copy_at(self, copy: u64) -> u64 {
        self.at + copy * self.bytes
    }
}

/// `N` bytes at `at`, which start with `magic`.
fn part<const N: usize>(file: &mut dyn FileRead, at: u64, magic: &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    read_exact_at(file, at, &mut bytes)?;
    if bytes.starts_with(magic) { Ok(bytes) } else { Err(unreadable(Part::Diff)) }
}

/// `copies` copies of `level`'s bits from copy `first`, when small.
fn bitmap(file: &mut dyn FileRead, level: Level, first: u64, copies: u64) -> io::Result<Vec<u8>> {
    let length = usize::try_from(level.bytes * copies).ok().filter(|_| level.bytes <= BITMAP_BYTES_MAX);
    let mut bits = vec![0u8; length.ok_or_else(|| unreadable(Part::Diff))?];
    read_exact_at(file, level.copy_at(first), &mut bits)?;
    Ok(bits)
}

/// Bit `index` of little-endian words, each from its top bit.
fn bit(bitmap: &[u8], index: u64) -> Option<u64> {
    let word = u32_le(bitmap, usize::try_from(index / BITS_PER_WORD).ok()?.checked_mul(WORD_BYTES)?)?;
    Some(u64::from((word >> (BITS_PER_WORD - 1 - index % BITS_PER_WORD)) & 1))
}

/// The data a DIFF file holds.
pub struct Diff {
    file: Box<dyn FileRead>,
    level2: Level,
    level3: Level,
    /// The active copy of level 1.
    level1_bits: Vec<u8>,
    /// Both copies of level 2.
    level2_bits: Vec<u8>,
    /// Where the data starts within level 3.
    data_at: u64,
    data_bytes: u64,
}

impl Diff {
    pub fn open(mut file: Box<dyn FileRead>) -> io::Result<Diff> {
        let header: [u8; HEADER_BYTES] = part(file.as_mut(), HEADER_AT, b"DIFF")?;
        let active = if u32_le(&header, ACTIVE_TABLE_AT) == Some(0) { PRIMARY_TABLE_AT } else { SECONDARY_TABLE_AT };
        let found = u64_le(&header, active).zip(u64_le(&header, PARTITION_AT));
        let (table, partition) = found.ok_or_else(|| unreadable(Part::Diff))?;
        let difi: [u8; DIFI_BYTES] = part(file.as_mut(), table, b"DIFI")?;
        if difi[EXTERNAL_DATA_AT] != 0 {
            return Err(unreadable(Part::External));
        }
        let offset =
            |field| u64_le(&difi, field).and_then(|at| table.checked_add(at)).ok_or_else(|| unreadable(Part::Diff));
        let dpfs: [u8; DPFS_BYTES] = part(file.as_mut(), offset(DPFS_OFFSET_AT)?, b"DPFS")?;
        let ivfc: [u8; IVFC_BYTES] = part(file.as_mut(), offset(IVFC_OFFSET_AT)?, b"IVFC")?;
        let file_bytes = file.size();
        let level = |index| Level::parse(&dpfs, index, partition, file_bytes).ok_or_else(|| unreadable(Part::Diff));
        let (level1, level2, level3) = (level(0)?, level(1)?, level(2)?);
        let data = u64_le(&ivfc, DATA_LEVEL_AT).zip(u64_le(&ivfc, DATA_LEVEL_AT + LEVEL_SIZE_AT));
        let inside = |(at, bytes): (u64, u64)| at.checked_add(bytes).is_some_and(|end| end <= level3.bytes);
        let (data_at, data_bytes) = data.filter(|data| inside(*data)).ok_or_else(|| unreadable(Part::Diff))?;
        let level1_bits = bitmap(file.as_mut(), level1, u64::from(difi[LEVEL1_COPY_AT] != 0), 1)?;
        let level2_bits = bitmap(file.as_mut(), level2, 0, 2)?;
        Ok(Diff { file, level2, level3, level1_bits, level2_bits, data_at, data_bytes })
    }

    /// The copy of level 3 that holds `block`.
    fn copy_of(&self, block: u64) -> Option<u64> {
        let level2_copy = bit(&self.level1_bits, (block / u64::from(u8::BITS)) >> self.level2.block_shift)?;
        let start = usize::try_from(level2_copy * self.level2.bytes).ok()?;
        bit(self.level2_bits.get(start..start + usize::try_from(self.level2.bytes).ok()?)?, block)
    }
}

impl FileRead for Diff {
    fn size(&self) -> u64 {
        self.data_bytes
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.data_bytes.saturating_sub(offset);
        let wanted = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let block_bytes = 1u64 << self.level3.block_shift;
        let mut done = 0;
        while done < wanted {
            let at = self.data_at + offset + done as u64;
            let piece = usize::try_from(block_bytes - at % block_bytes).map_or(wanted - done, |n| n.min(wanted - done));
            let copy = self.copy_of(at >> self.level3.block_shift).ok_or_else(|| unreadable(Part::Diff))?;
            read_exact_at(self.file.as_mut(), self.level3.copy_at(copy) + at, &mut buffer[done..done + piece])?;
            done += piece;
        }
        Ok(wanted)
    }
}
