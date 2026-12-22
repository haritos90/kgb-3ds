//! Codes TWiLight Menu++ builds per game for nds-bootstrap.

use std::io;

use super::{BOOTSTRAP_GAME, BOOTSTRAP_SECTION, BOOTSTRAP_SETTINGS, settings};
use crate::bytes::{c_str, u16_le, u32_le};
use crate::card::{self, read_capped, read_exact_at, write_whole};
use crate::paths;
use crate::platform::{FileRead, Fs};
use crate::roms::ini;
use crate::state::Note;
use crate::storage::{CHECKED_FILE, REMOVED_FILE};

/// Cheat codes the menu builds for the game it starts.
pub(super) const CHEATS: &str = "/_nds/nds-bootstrap/cheatData.bin";
/// Widescreen codes; while there, the screen turns wide.
pub(super) const WIDESCREEN: &str = "/_nds/nds-bootstrap/wideCheatData.bin";
/// Widescreen codes by file name, else by code and CRC.
const WIDE_FOLDER: &str = "/_nds/TWiLightMenu/extras/widescreen";
/// Else from this pack: a 16-byte head, then its index.
const WIDE_PACK: &str = "/_nds/TWiLightMenu/extras/widescreen.pck";
const PACK_MAGIC: &[u8] = b".PCK";
const PACK_HEAD_BYTES: usize = 8;
const PACK_INDEX_AT: u64 = 16;
/// An index entry: code, CRC16, offset and size.
const ENTRY_BYTES: usize = 16;
const ENTRY_CRC_AT: usize = 4;
const ENTRY_OFFSET_AT: usize = 6;
const ENTRY_SIZE_AT: usize = 10;
/// Index bytes read at once.
const BLOCK_BYTES: usize = 4096;
/// An entry's CRC16 that fits every revision.
const ANY_REVISION: u16 = 0xFFFF;
/// nds-bootstrap applies no more codes than this.
const CODES_MAX_BYTES: u64 = 0x4000;
/// The header's game code and the header's own CRC16.
const CODE_AT: usize = 0x0C;
const CODE_BYTES: usize = 4;
const HEADER_CRC_AT: usize = 0x15E;
/// More is no list of removed files.
const LIST_MAX_BYTES: u64 = 4 * 1024;

/// The game a handover starts.
pub(super) struct Game<'a> {
    /// As TWiLight Menu++ writes it, from `sd:`.
    pub path: &'a str,
    pub header: &'a [u8],
    pub is_homebrew: bool,
}

/// The codes there that are not provably `game`'s own.
pub(super) fn stale(fs: &dyn Fs, game: &Game<'_>) -> Vec<&'static str> {
    // The menu builds none for homebrew.
    if game.is_homebrew {
        return vec![CHEATS, WIDESCREEN];
    }
    // The menu names its game there, then builds its cheats.
    let bootstrap = settings(fs, BOOTSTRAP_SETTINGS).ok();
    let named = bootstrap.as_deref().and_then(|text| ini::value(text, BOOTSTRAP_SECTION, BOOTSTRAP_GAME));
    // Earlier launches named their game and kept another's cheats.
    let is_checked = card::metadata(fs, CHECKED_FILE).ok().flatten().is_some();
    let owned = [(CHEATS, is_checked && named == Some(game.path)), (WIDESCREEN, is_own_widescreen(fs, game))];
    owned.into_iter().filter(|(_, is_own)| !is_own).map(|(file, _)| file).collect()
}

/// Removes `files` where there, listing them for the next start.
pub(super) fn remove(fs: &dyn Fs, files: &[&str]) -> io::Result<()> {
    let mut removed = String::new();
    for file in files {
        match fs.remove_file(file) {
            Ok(()) => removed.extend([*file, "\n"]),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    if !removed.is_empty() {
        write_whole(fs, REMOVED_FILE, removed.as_bytes())?;
    }
    if card::metadata(fs, CHECKED_FILE)?.is_none() {
        write_whole(fs, CHECKED_FILE, &[])?;
    }
    Ok(())
}

/// Says once which codes the last launch removed.
pub fn removed(fs: &dyn Fs) -> Vec<Note> {
    let list = match card::read_kept(fs, REMOVED_FILE, LIST_MAX_BYTES) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        read => read.unwrap_or_default(),
    };
    let said: Vec<Note> = String::from_utf8_lossy(&list).lines().map(Note::ds_codes_removed).collect();
    let left = card::remove_kept(fs, REMOVED_FILE).err().map(|error| Note::remove_failed(REMOVED_FILE, &error));
    said.into_iter().chain(left).collect()
}

/// Whether the widescreen codes there are those the menu copies.
fn is_own_widescreen(fs: &dyn Fs, game: &Game<'_>) -> bool {
    let Ok(there) = read_capped(fs, WIDESCREEN, CODES_MAX_BYTES) else { return false };
    own_widescreen(fs, game).ok().flatten().is_some_and(|own| own == there)
}

/// The widescreen codes the menu copies for `game`.
fn own_widescreen(fs: &dyn Fs, game: &Game<'_>) -> io::Result<Option<Vec<u8>>> {
    let code = game.header.get(CODE_AT..CODE_AT + CODE_BYTES).filter(|code| code.iter().all(u8::is_ascii_alphanumeric));
    let (Some(code), Some(crc)) = (code, u16_le(game.header, HEADER_CRC_AT)) else { return Ok(None) };
    let by_code = format!("{}-{crc:X}.bin", String::from_utf8_lossy(code));
    for name in [format!("{}.bin", paths::name(game.path)), by_code] {
        let file = paths::join(WIDE_FOLDER, &name);
        if card::metadata(fs, &file)?.is_some() {
            return read_capped(fs, &file, CODES_MAX_BYTES).map(Some);
        }
    }
    packed(fs, code, crc)
}

/// The pack's codes for a game, by the menu's search.
fn packed(fs: &dyn Fs, code: &[u8], crc: u16) -> io::Result<Option<Vec<u8>>> {
    let mut file = match fs.open(WIDE_PACK) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        opened => opened?,
    };
    let mut head = [0; PACK_HEAD_BYTES];
    read_exact_at(file.as_mut(), 0, &mut head)?;
    let count = u32_le(&head, PACK_MAGIC.len()).map_or(0, u64::from);
    if !head.starts_with(PACK_MAGIC) {
        return Ok(None);
    }
    let mut is_code_seen = false;
    // The menu reads one entry past the count.
    let found = entries(file.as_mut(), PACK_INDEX_AT, count + 1, |entry| {
        if c_str(&entry[..CODE_BYTES]) != code {
            return if is_code_seen { Step::Stop } else { Step::Next };
        }
        is_code_seen = true;
        let revision = u16_le(entry, ENTRY_CRC_AT);
        let place = (u32_le(entry, ENTRY_OFFSET_AT), u32_le(entry, ENTRY_SIZE_AT));
        match place {
            (Some(offset), Some(size)) if revision == Some(ANY_REVISION) || revision == Some(crc) => {
                Step::Found((offset, size))
            }
            _ => Step::Next,
        }
    })?;
    // Found at offset zero, the menu writes nothing.
    let Some((offset, size)) = found.filter(|(offset, _)| *offset > 0) else { return Ok(None) };
    if u64::from(size) > CODES_MAX_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut codes = vec![0; size as usize];
    read_exact_at(file.as_mut(), u64::from(offset), &mut codes)?;
    Ok(Some(codes))
}

/// What an index entry means to the search.
enum Step<T> {
    Next,
    Stop,
    Found(T),
}

/// Reads up to `most` index entries from `at`, by blocks.
fn entries<T>(
    file: &mut dyn FileRead,
    at: u64,
    most: u64,
    mut each: impl FnMut(&[u8; ENTRY_BYTES]) -> Step<T>,
) -> io::Result<Option<T>> {
    let mut block = [0; BLOCK_BYTES];
    let end = most.saturating_mul(ENTRY_BYTES as u64).saturating_add(at).min(file.size());
    let mut start = at;
    while start + ENTRY_BYTES as u64 <= end {
        let left = usize::try_from(end - start).map_or(BLOCK_BYTES, |left| left.min(BLOCK_BYTES));
        let length = left - left % ENTRY_BYTES;
        read_exact_at(file, start, &mut block[..length])?;
        for entry in block[..length].as_chunks::<ENTRY_BYTES>().0 {
            match each(entry) {
                Step::Next => {}
                Step::Stop => return Ok(None),
                Step::Found(found) => return Ok(Some(found)),
            }
        }
        start += length as u64;
    }
    Ok(None)
}
