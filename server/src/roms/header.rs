//! A DS or GBA game file's header and banner.

use std::io;
use std::ops::Range;

use crate::banner;
use crate::bytes::{c_str, u32_le};
use crate::card::read_exact_at;
use crate::platform::FileRead;
use crate::retroarch::system::System;

/// Enough of either header for every field read.
const HEADER_BYTES: usize = 0x200;
const DS_TITLE: Range<usize> = 0x00..0x0C;
const DS_CODE: Range<usize> = 0x0C..0x10;
const BANNER_OFFSET_AT: usize = 0x68;
const GBA_TITLE: Range<usize> = 0xA0..0xAC;
const GBA_CODE: Range<usize> = 0xAC..0xB0;
/// The header byte that names which consoles run it.
pub(crate) const UNIT_CODE_AT: u64 = 0x12;
/// The unit code of software only a DSi runs.
pub(crate) const DSI_ONLY: u8 = 0x03;
/// Where the ARM9 code sits, starts and loads.
const ARM9_ROM_AT: usize = 0x20;
const ARM9_ENTRY_AT: usize = 0x24;
const ARM9_LOAD_AT: usize = 0x28;
/// Where a DS game's ARM9 code may run.
const MAIN_MEMORY: Range<u32> = 0x0200_0000..0x0300_0000;
/// A packed game's title; a game with early code.
const PACKED: &[u8] = b"NDZ1";
const EARLY_CODE: &[u8] = b"BIG";
const EARLY_ENTRY: u32 = 0x0200_0800;
/// Encrypted games, which start without the SDK's code.
const MODCRYPTED: &[u8] = b"HNA";
/// The SDK's first two words; a splash branches first.
const SDK_FIRST: u32 = 0xE3A0_C301;
const BRANCHES: Range<u32> = 0xEA00_0000..0xEC00_0000;
const SDK_SECOND: u32 = 0xE58C_C208;
/// The SDK versions' next two words.
const SDK_CALLS: Range<u32> = 0xEB00_0000..0xEC00_0000;
const SDK_MOVES: Range<u32> = 0xE3A0_0000..0xE3A0_1000;
const SDK_TAILS: [[u32; 2]; 2] = [[0xE1DC_00B6, 0xE350_0000], [0xEAFF_FFFF, 0xE1DC_00B6]];
const START_WORDS: usize = 4;

/// The console a game file is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RomKind {
    #[default]
    Ds,
    Gba,
    /// An older system's, which a RetroArch core runs.
    Retro(System),
}

/// A game file's header fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// Such as `DASHKARTS DS`; empty when unreadable.
    pub title: String,
    /// Such as `AMCE`; empty when unreadable.
    pub code: String,
    pub is_dsi_only: bool,
    /// Not built with Nintendo's SDK.
    pub is_homebrew: bool,
    /// Where a DS banner starts.
    pub banner_at: Option<u64>,
}

/// Printable ASCII up to the first zero, trimmed.
fn text(bytes: &[u8]) -> String {
    let shown = c_str(bytes).iter().copied();
    let text: String = shown.map(char::from).collect();
    if text.chars().all(|character| character.is_ascii_graphic() || character == ' ') {
        text.trim().to_string()
    } else {
        String::new()
    }
}

/// A game code is four capitals or digits.
fn code(bytes: &[u8]) -> String {
    let is_code = bytes.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
    if is_code { text(bytes) } else { String::new() }
}

/// The first words of a valid header's ARM9 code.
fn arm9_start(file: &mut dyn FileRead, head: &[u8]) -> Option<[u32; START_WORDS]> {
    let word = |at| u32_le(head, at);
    let (load, entry) = (word(ARM9_LOAD_AT)?, word(ARM9_ENTRY_AT)?);
    if !MAIN_MEMORY.contains(&load) || !MAIN_MEMORY.contains(&entry) {
        return None;
    }
    let entry = if head[DS_CODE].starts_with(EARLY_CODE) { EARLY_ENTRY } else { entry };
    let at = u64::from(word(ARM9_ROM_AT)?).checked_add(u64::from(entry))?.checked_sub(u64::from(load))?;
    let mut bytes = [0u8; START_WORDS * 4];
    read_exact_at(file, at, &mut bytes).ok()?;
    Some(std::array::from_fn(|i| u32_le(&bytes, i * 4).unwrap_or_default()))
}

/// Homebrew unless its code starts as Nintendo's SDK builds it.
fn is_homebrew(file: &mut dyn FileRead, head: &[u8]) -> bool {
    if head.starts_with(PACKED) {
        return false;
    }
    let Some([first, second, third, fourth]) = arm9_start(file, head) else { return false };
    let is_sdk_start = (first == SDK_FIRST || BRANCHES.contains(&first)) && second == SDK_SECOND;
    if !is_sdk_start {
        return !head[DS_CODE].starts_with(MODCRYPTED);
    }
    let is_sdk = (SDK_CALLS.contains(&third) && SDK_MOVES.contains(&fourth)) || SDK_TAILS.contains(&[third, fourth]);
    !is_sdk
}

/// The header's fields; a short file gives what it holds.
pub fn read(file: &mut dyn FileRead, kind: RomKind) -> io::Result<Header> {
    let mut head = [0u8; HEADER_BYTES];
    let size = usize::try_from(file.size()).unwrap_or(HEADER_BYTES).min(HEADER_BYTES);
    read_exact_at(file, 0, &mut head[..size])?;
    Ok(match kind {
        RomKind::Ds => Header {
            title: text(&head[DS_TITLE]),
            code: code(&head[DS_CODE]),
            is_dsi_only: head[UNIT_CODE_AT as usize] == DSI_ONLY,
            is_homebrew: is_homebrew(file, &head),
            banner_at: u32_le(&head, BANNER_OFFSET_AT).filter(|at| *at != 0).map(u64::from),
        },
        RomKind::Gba => Header { title: text(&head[GBA_TITLE]), code: code(&head[GBA_CODE]), ..Header::default() },
        RomKind::Retro(_) => Header::default(),
    })
}

/// The banner at `at`, zero past the file's end.
pub fn banner(file: &mut dyn FileRead, at: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0u8; banner::SIZE];
    let held = usize::try_from(file.size().saturating_sub(at)).unwrap_or(banner::SIZE).min(banner::SIZE);
    read_exact_at(file, at, &mut bytes[..held])?;
    Ok(bytes)
}
