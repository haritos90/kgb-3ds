//! Gzip files from `tools/homebrew.py`, unpacked within a limit.

use miniz_oxide::inflate::decompress_to_vec_with_limit;

use crate::bytes::u32_le;

const MAGIC: [u8; 2] = [0x1f, 0x8b];
const DEFLATE: u8 = 8;
const HEADER_BYTES: usize = 10;
const TRAILER_BYTES: usize = 8;
const FLAGS_AT: usize = 3;
const HAS_HEADER_CRC: u8 = 2;
const HAS_EXTRA: u8 = 4;
const HAS_NAME: u8 = 8;
const HAS_COMMENT: u8 = 16;
/// Flags a header may carry; the rest are reserved.
const KNOWN_FLAGS: u8 = 1 | HAS_HEADER_CRC | HAS_EXTRA | HAS_NAME | HAS_COMMENT;

/// Why a gzip file did not unpack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    /// Not a gzip file, or cut short.
    NotGzip,
    /// The stream is broken.
    Corrupt,
    /// It unpacks to more than allowed.
    TooLarge,
    /// Its checksum or length disagrees.
    Mismatch,
}

/// Where the deflate stream starts.
fn stream_start(file: &[u8]) -> Option<usize> {
    let flags = *file.get(FLAGS_AT)?;
    if file.get(..2)? != MAGIC || *file.get(2)? != DEFLATE || flags & !KNOWN_FLAGS != 0 {
        return None;
    }
    let mut at = HEADER_BYTES;
    if flags & HAS_EXTRA != 0 {
        let length = usize::from(u16::from_le_bytes([*file.get(at)?, *file.get(at + 1)?]));
        at += 2 + length;
    }
    for flag in [HAS_NAME, HAS_COMMENT] {
        if flags & flag != 0 {
            at += file.get(at..)?.iter().position(|byte| *byte == 0)? + 1;
        }
    }
    Some(at + if flags & HAS_HEADER_CRC != 0 { 2 } else { 0 })
}

/// The one member of `file`, at most `most` bytes unpacked.
pub fn gunzip(file: &[u8], most: usize) -> Result<Vec<u8>, Damage> {
    let start = stream_start(file).ok_or(Damage::NotGzip)?;
    let end = file.len().checked_sub(TRAILER_BYTES).filter(|end| *end >= start).ok_or(Damage::NotGzip)?;
    let bytes = decompress_to_vec_with_limit(&file[start..end], most).map_err(|error| match error.status {
        miniz_oxide::inflate::TINFLStatus::HasMoreOutput => Damage::TooLarge,
        _ => Damage::Corrupt,
    })?;
    let is_whole =
        u32_le(file, end) == Some(crc32fast::hash(&bytes)) && u32_le(file, end + 4) == Some(bytes.len() as u32);
    if is_whole { Ok(bytes) } else { Err(Damage::Mismatch) }
}

#[cfg(test)]
pub(super) mod tests;
