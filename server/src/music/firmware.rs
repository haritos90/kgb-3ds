//! The sound firmware file, copied from the HOME Menu's code.

use std::io;

use sha2::{Digest, Sha256};

use crate::bytes::{u16_le, u32_le};
use crate::card::{read_capped, read_exact_at, write_whole};
use crate::failure::Failure;
use crate::platform::{ExefsPart, Fs, Media, Titles};

/// Where the sound service looks for it.
pub const PATH: &str = "/3ds/dspfirm.cdc";
const FOLDER: &str = "/3ds";
/// HOME Menus: America, Japan, Europe, China, Korea, Taiwan.
pub const HOME_MENUS: [u64; 6] = [
    0x0004_0030_0000_8F02,
    0x0004_0030_0000_8202,
    0x0004_0030_0000_9802,
    0x0004_0030_0000_A102,
    0x0004_0030_0000_A902,
    0x0004_0030_0000_B102,
];
/// The HOME Menu's code is a few megabytes.
const CODE_MAX_BYTES: u64 = 8 * 1024 * 1024;
const UNPACKED_MAX_BYTES: usize = 16 * 1024 * 1024;

const MAGIC: &[u8; 4] = b"DSP1";
/// The signature before the magic.
const SIGNATURE_BYTES: usize = 0x100;
const TOTAL_SIZE_AT: usize = 0x104;
const SURROUND_MEMORY_AT: usize = 0x10D;
const SEGMENT_COUNT_AT: usize = 0x10E;
const ZEROS_AT: usize = 0x118;
const SEGMENTS_AT: usize = 0x120;
const SEGMENT_BYTES: usize = 0x30;
const SEGMENT_MEMORY_AT: usize = 0x0F;
const SEGMENT_HASH_AT: usize = 0x10;
const SEGMENT_HASH_BYTES: usize = 0x20;
const SEGMENTS_MAX: u8 = 10;
const FIRMWARE_MAX_BYTES: usize = 0x80000;
/// Program, data, or both.
const MEMORY_TYPES_MAX: u8 = 2;
/// Two words close the packed code.
const FOOTER_BYTES: usize = 8;

/// What `make` found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Made {
    /// The file was already there.
    Present,
    Written,
}

/// Unpacks a `.code` packed backwards, in place.
pub fn unpack(mut code: Vec<u8>) -> Option<Vec<u8>> {
    let packed = code.len();
    let footer = packed.checked_sub(FOOTER_BYTES)?;
    let bounds = u32_le(&code, footer)?;
    let extra = u32_le(&code, footer + 4)? as usize;
    let header = (bounds >> 24) as usize;
    let stop = packed.checked_sub((bounds & 0x00FF_FFFF) as usize)?;
    let mut index = packed.checked_sub(header).filter(|index| *index >= stop && header >= FOOTER_BYTES)?;
    let unpacked = packed.checked_add(extra).filter(|size| *size <= UNPACKED_MAX_BYTES)?;
    code.resize(unpacked, 0);
    let mut out = unpacked;
    while index > stop {
        index -= 1;
        let control = code[index];
        for bit in 0..8 {
            if index <= stop {
                break;
            }
            if control & (0x80 >> bit) == 0 {
                index -= 1;
                out = out.checked_sub(1)?;
                code[out] = code[index];
                continue;
            }
            index = index.checked_sub(2)?;
            let pair = usize::from(u16_le(&code, index)?);
            let length = (pair >> 12) + 3;
            let distance = (pair & 0x0FFF) + 2;
            for _ in 0..length {
                let from = out.checked_add(distance).filter(|from| *from < unpacked)?;
                out = out.checked_sub(1)?;
                code[out] = code[from];
            }
        }
    }
    Some(code)
}

/// The firmware in `code`: its signature, header and segments.
pub fn find(code: &[u8]) -> Option<&[u8]> {
    let mut at = SIGNATURE_BYTES;
    while let Some(offset) = code.get(at..)?.windows(MAGIC.len()).position(|window| window == MAGIC) {
        let magic = at + offset;
        if magic % 4 == 0 {
            let start = magic - SIGNATURE_BYTES;
            if let Some(firmware) = checked(&code[start..]) {
                return Some(firmware);
            }
        }
        at = magic + 1;
    }
    None
}

/// The firmware heading `bytes`, when header and hashes hold.
fn checked(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.get(SIGNATURE_BYTES..SIGNATURE_BYTES + MAGIC.len()) != Some(MAGIC.as_slice()) {
        return None;
    }
    let total = u32_le(bytes, TOTAL_SIZE_AT)? as usize;
    let count = *bytes.get(SEGMENT_COUNT_AT)?;
    let firmware =
        bytes.get(..total).filter(|_| (SEGMENTS_AT + SEGMENT_BYTES..=FIRMWARE_MAX_BYTES).contains(&total))?;
    let is_sane = (1..=SEGMENTS_MAX).contains(&count)
        && firmware[SURROUND_MEMORY_AT] <= MEMORY_TYPES_MAX
        && firmware[ZEROS_AT..ZEROS_AT + 8].iter().all(|byte| *byte == 0);
    let segment_fits = |slot: usize| {
        let head = SEGMENTS_AT + slot * SEGMENT_BYTES;
        let (Some(offset), Some(size)) = (u32_le(firmware, head), u32_le(firmware, head + 8)) else { return false };
        let Some(kind) = firmware.get(head + SEGMENT_MEMORY_AT) else { return false };
        let Some(expected) = firmware.get(head + SEGMENT_HASH_AT..head + SEGMENT_HASH_AT + SEGMENT_HASH_BYTES) else {
            return false;
        };
        let Some(end) = (offset as usize).checked_add(size as usize) else { return false };
        let Some(segment) = firmware.get(offset as usize..end) else { return false };
        *kind <= MEMORY_TYPES_MAX && Sha256::digest(segment).as_slice() == expected
    };
    (is_sane && (0..usize::from(count)).all(segment_fits)).then_some(firmware)
}

/// The firmware from one HOME Menu's code, unpacked when packed.
fn from_title(titles: &dyn Titles, id: u64) -> io::Result<Vec<u8>> {
    let mut file = titles.open_exefs(id, Media::Nand, ExefsPart::Code)?;
    let size = file.size();
    if size > CODE_MAX_BYTES {
        return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
    }
    let mut code = Vec::new();
    code.try_reserve_exact(size as usize).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    code.resize(size as usize, 0);
    read_exact_at(file.as_mut(), 0, &mut code)?;
    if let Some(firmware) = find(&code) {
        return Ok(firmware.to_vec());
    }
    let code = unpack(code).ok_or_else(missing)?;
    find(&code).map(<[u8]>::to_vec).ok_or_else(missing)
}

fn missing() -> io::Error {
    Failure::SoundFirmwareMissing.io(io::ErrorKind::NotFound)
}

/// HOME Menu title ID matching a console region code.
fn menu_for_region(region: u8) -> Option<u64> {
    match region {
        0 => Some(HOME_MENUS[1]),
        1 => Some(HOME_MENUS[0]),
        2 | 3 => Some(HOME_MENUS[2]),
        4 => Some(HOME_MENUS[3]),
        5 => Some(HOME_MENUS[4]),
        6 => Some(HOME_MENUS[5]),
        _ => None,
    }
}

/// Writes the firmware unless a valid copy exists.
pub fn make(titles: &dyn Titles, fs: &dyn Fs, region: Option<u8>) -> io::Result<Made> {
    if let Ok(existing) = read_capped(fs, PATH, FIRMWARE_MAX_BYTES as u64)
        && checked(&existing).is_some_and(|valid| valid.len() == existing.len())
    {
        return Ok(Made::Present);
    }
    let preferred = region.and_then(menu_for_region);
    let menus = preferred.into_iter().chain(HOME_MENUS.into_iter().filter(|&id| Some(id) != preferred));
    let mut cause = missing();
    for id in menus {
        match from_title(titles, id) {
            Ok(firmware) => {
                if fs.stat(FOLDER).is_err() {
                    fs.mkdir(FOLDER)?;
                }
                write_whole(fs, PATH, &firmware)?;
                return Ok(Made::Written);
            }
            // Another region's menu is simply absent.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => cause = error,
        }
    }
    Err(cause)
}

#[cfg(test)]
mod tests;
