//! Older systems' game files, started by RetroArch's core titles.

pub mod system;
#[cfg(test)]
mod tests;

use std::sync::Arc;

pub use self::system::{Core, System};
use crate::card;
use crate::failure::Failure;
use crate::platform::{Fs, HMAC_BYTES, Handoff, Media, Power, Title};
use crate::roms::{Rom, RomKind};

/// RetroArch's own program, a core title's first argument.
const PROGRAM: &str = "sdmc:/retroarch/retroarch.3dsx";
/// The drive RetroArch names the SD card by.
const DRIVE: &str = "sdmc:";
/// The program, then the game.
const ARGUMENT_COUNT: u32 = 2;
/// A core title reads arguments only behind these bytes.
const ARGUMENTS_HMAC: [u8; HMAC_BYTES] = [
    0x1d, 0x78, 0xff, 0xb9, 0xc5, 0xbc, 0x78, 0xb7, 0xac, 0x29, 0x1d, 0x3e, 0x16, 0xd0, 0xcf, 0x53, 0xef, 0x12, 0x58,
    0x83, 0xb6, 0x9e, 0x2f, 0x79, 0x47, 0xf9, 0x35, 0x61, 0xeb, 0x50, 0xd7, 0x67,
];
/// RetroArch's paths hold 512 bytes, the closing zero included.
const ARGUMENT_MAX_BYTES: usize = 511;
/// Anywhere in a path, these make RetroArch open an archive.
const ARCHIVE_MARKS: [&str; 6] = [".7z#", ".zip#", ".zst#", ".apk#", ".rar#", ".bz2#"];
/// Past the drive, the card's driver refuses this letter.
const DRIVE_MARK: char = ':';

/// Whether a core title may start `rom`.
pub fn starts(rom: &Rom) -> bool {
    matches!(rom.kind, RomKind::Retro(_))
}

/// The core a launch starts, and its jump.
#[derive(Debug, PartialEq, Eq)]
pub struct Launching {
    pub core: Core,
    pub power: Power,
}

/// Checks what starting the game at `path` needs, reading only.
pub fn prepare(fs: &dyn Fs, titles: Option<&[Title]>, path: &str) -> Result<Launching, Failure> {
    let (core, media) = chosen(titles, path)?;
    if card::metadata(fs, path).map_err(|error| Failure::of_io(&error))?.is_none_or(|entry| entry.is_folder) {
        return Err(Failure::NotFound);
    }
    let handoff = Arc::new(handoff(path)?);
    Ok(Launching { core, power: Power::LaunchWith(core.title_id(), media, handoff) })
}

/// The core `prepare` picks for `path`, started with no game.
pub fn prepare_menu(titles: Option<&[Title]>, path: &str) -> Result<Launching, Failure> {
    let (core, media) = chosen(titles, path)?;
    Ok(Launching { core, power: Power::Launch(core.title_id(), media) })
}

/// The first installed core taking `path`, and its media.
fn chosen(titles: Option<&[Title]>, path: &str) -> Result<(Core, Media), Failure> {
    let system = System::of(path).ok_or(Failure::NotLaunchable)?;
    let titles = titles.ok_or(Failure::TitlesUnread)?;
    let (core, title) = system.installed(titles, path).ok_or(Failure::CoreMissing)?;
    Ok((core, title.media.unwrap_or(Media::Sd)))
}

/// The jump's parameter, as RetroArch hands a game to cores.
pub fn handoff(path: &str) -> Result<Handoff, Failure> {
    let folded = path.to_ascii_lowercase();
    if path.contains([DRIVE_MARK, '\0']) || ARCHIVE_MARKS.iter().any(|mark| folded.contains(mark)) {
        return Err(Failure::CorePathUnreadable);
    }
    let game = format!("{DRIVE}{path}");
    if game.len() > ARGUMENT_MAX_BYTES {
        return Err(Failure::CorePathTooLong);
    }
    let mut parameter = Vec::with_capacity(4 + PROGRAM.len() + 1 + game.len() + 1);
    parameter.extend_from_slice(&ARGUMENT_COUNT.to_le_bytes());
    parameter.extend_from_slice(PROGRAM.as_bytes());
    parameter.push(0);
    parameter.extend_from_slice(game.as_bytes());
    parameter.push(0);
    Ok(Handoff { parameter, hmac: ARGUMENTS_HMAC })
}
