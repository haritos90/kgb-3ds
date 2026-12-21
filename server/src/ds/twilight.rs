//! Starting a DS game file through TWiLight Menu++'s last-run game.

mod codes;
pub mod rename;
#[cfg(test)]
mod tests;

use std::io;

use crate::bytes::u32_le;
use crate::card::{self, read_capped, read_exact_at, write_whole};
use crate::failure::Failure;
use crate::homebrew::Release;
use crate::homebrew::games::Holds;
use crate::paths;
use crate::platform::{Fs, Media, Power, Title};
use crate::roms::{DSI_ONLY, Rom, RomKind, UNIT_CODE_AT, ini};
use crate::state::Note;
use crate::storage::{self, AUTORUN_FILE};

use self::codes::Game;
pub use self::codes::removed;

/// The section holding TWiLight Menu++'s last-run game.
const SECTION: &str = "SRLOADER";
const AUTORUN: &str = "AUTORUNGAME";
/// Picks nds-bootstrap's nightly build when on.
const NIGHTLY: &str = "BOOTSTRAP_FILE";
/// TWiLight Menu++'s on and off; a missing key is off.
const ON: &str = "1";
const OFF: &str = "0";
/// A game file on the SD card, started from it.
const SD_LAUNCH: &str = "1";
const SD_DEVICE: &str = "0";
/// The drive TWiLight Menu++ names the SD card by.
const SD_DRIVE: &str = "sd:";
/// nds-bootstrap's builds: retail then homebrew, release then nightly.
const BOOTSTRAPS: [[&str; 2]; 2] = [
    ["/_nds/nds-bootstrap-release.nds", "/_nds/nds-bootstrap-nightly.nds"],
    ["/_nds/nds-bootstrap-hb-release.nds", "/_nds/nds-bootstrap-hb-nightly.nds"],
];
/// Started by TWiLight Menu++'s title; runs the last-run game.
const MENU_PROGRAM: &str = "/_nds/TWiLightMenu/main.srldr";
/// A smaller program is not a whole build.
const PROGRAM_MIN_BYTES: u64 = 16 * 1024;
/// Unset, a first start asks for language and region.
const FIRST_START: [(&str, &str); 2] = [("LANGUAGE_SET", ON), ("REGION_SET", ON)];
/// Homebrew builds of nds-bootstrap read their game here.
const BOOTSTRAP_SETTINGS: &str = "/_nds/nds-bootstrap.ini";
const BOOTSTRAP_SECTION: &str = "NDS-BOOTSTRAP";
const BOOTSTRAP_GAME: &str = "NDS_PATH";
/// No argument and no RAM disk, as TWiLight Menu++ writes.
const BOOTSTRAP_PLAIN: [(&str, &str); 2] = [("HOMEBREW_ARG", ""), ("RAM_DRIVE_PATH", "sd:/null.img")];
/// More is no launcher's settings file.
const SETTINGS_MAX_BYTES: u64 = 64 * 1024;
const MARKER_MAX_BYTES: u64 = 4 * 1024;
/// The DS header's auto-load hooks, ARM9 then ARM7.
const LOAD_HOOKS: [usize; 2] = [0x70, 0x74];
/// The whole DS header, as TWiLight Menu++ reads it.
const HEAD_BYTES: usize = 0x200;

/// TWiLight Menu++ as the homebrew table names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launcher {
    pub title: u64,
    /// Its settings file, which names the last-run game.
    pub settings: String,
}

impl Launcher {
    /// The release keeping DS games that has a title.
    pub fn find(releases: &[Release]) -> Option<Launcher> {
        releases.iter().find_map(|release| {
            let title = release.ids.iter().copied().find(|id| *id > u64::from(u32::MAX))?;
            let folder = release.games.folders.iter().find(|folder| folder.holds == Holds::DsGames)?;
            let settings = paths::normalize(&folder.reading.as_ref()?.file)?;
            Some(Launcher { title, settings })
        })
    }

    /// Its title among `titles`, which a launch needs installed.
    pub fn installed<'a>(&self, titles: &'a [Title]) -> Option<&'a Title> {
        titles.iter().find(|title| title.id == self.title)
    }
}

/// Whether TWiLight Menu++'s last-run game can be `rom`.
pub fn starts(rom: &Rom) -> bool {
    rom.kind == RomKind::Ds && !rom.is_dsi_only
}

/// What a launch writes, then the jump that starts it.
#[derive(Debug, PartialEq, Eq)]
pub struct Handover {
    /// Codes made for another game, removed first.
    stale: Vec<&'static str>,
    /// Each file with its new text, in writing order.
    writes: Vec<(String, String)>,
    /// The autorun value to put back, in which file.
    put_back: Option<(String, String)>,
    pub power: Power,
}

/// Checks what launching `path` needs, reading only.
pub fn prepare(
    fs: &dyn Fs,
    launcher: Option<&Launcher>,
    titles: Option<&[Title]>,
    path: &str,
) -> Result<Handover, Failure> {
    let launcher = launcher.ok_or(Failure::TwilightMissing)?;
    let titles = titles.ok_or(Failure::TitlesUnread)?;
    let title = launcher.installed(titles).ok_or(Failure::TwilightMissing)?;
    if !has_program(fs, MENU_PROGRAM)? {
        return Err(Failure::TwilightFilesMissing);
    }
    let head = head(fs, path)?;
    // DSiWare starts with another launch type.
    if head.get(UNIT_CODE_AT as usize) == Some(&DSI_ONLY) {
        return Err(Failure::NotLaunchable);
    }
    let is_homebrew = is_homebrew(&head);
    let text = settings(fs, &launcher.settings)?;
    let is_nightly = ini::value(&text, SECTION, NIGHTLY) == Some(ON);
    if !has_program(fs, BOOTSTRAPS[usize::from(is_homebrew)][usize::from(is_nightly)])? {
        return Err(Failure::BootstrapMissing);
    }
    // Last: renaming is offered only once all else is ready.
    let game = sd_path(path).ok_or(Failure::GamePathUnwritable)?;
    // Its saves would be written inside the undo space.
    if storage::is_undo(path) {
        return Err(Failure::UndoPrivate);
    }
    let mut keys = vec![
        ("ROM_PATH", game.as_str()),
        ("LAUNCH_TYPE", SD_LAUNCH),
        ("PREVIOUS_USED_DEVICE", SD_DEVICE),
        ("SLOT1_LAUNCHED", OFF),
        ("HOMEBREW_BOOTSTRAP", if is_homebrew { ON } else { OFF }),
        (AUTORUN, ON),
    ];
    // TWiLight Menu++ writes the section whole, these keys with it.
    if !ini::has_section(&text, SECTION) {
        keys.extend(FIRST_START);
    }
    let old = ini::value(&text, SECTION, AUTORUN);
    let remembered = (old != Some(ON)).then(|| old.unwrap_or(OFF).to_string());
    let new = ini::with_keys(&text, SECTION, &keys).ok_or(Failure::GamePathUnwritable)?;
    let mut writes = Vec::new();
    // The last-run start writes this file only for retail games.
    if is_homebrew {
        let text = settings(fs, BOOTSTRAP_SETTINGS)?;
        let mut pairs = vec![(BOOTSTRAP_GAME, game.as_str())];
        pairs.extend(BOOTSTRAP_PLAIN);
        let named = ini::with_keys(&text, BOOTSTRAP_SECTION, &pairs).ok_or(Failure::GamePathUnwritable)?;
        writes.push((BOOTSTRAP_SETTINGS.to_string(), named));
    }
    writes.push((launcher.settings.clone(), new));
    let stale = codes::stale(fs, &Game { path: &game, header: &head, is_homebrew });
    let power = Power::Launch(title.id, title.media.unwrap_or(Media::Nand));
    Ok(Handover { stale, writes, put_back: remembered.map(|value| (launcher.settings.clone(), value)), power })
}

/// Whether TWiLight Menu++ reads `letter` back; libfat keeps 16 bits.
fn is_readable(letter: char) -> bool {
    u32::from(letter) <= 0xFFFF && !letter.is_control()
}

/// `path` as TWiLight Menu++ reads it back, else None.
fn sd_path(path: &str) -> Option<String> {
    // Readers trim blanks at the end.
    let is_whole = !path.ends_with([' ', '\t']);
    (path.chars().all(is_readable) && is_whole).then(|| format!("{SD_DRIVE}{path}"))
}

/// Homebrew: both auto-load hooks zero; Nintendo's tools set them.
fn is_homebrew(head: &[u8]) -> bool {
    LOAD_HOOKS.iter().all(|at| u32_le(head, *at) == Some(0))
}

/// The game file's first header bytes, fewer when short.
fn head(fs: &dyn Fs, path: &str) -> Result<Vec<u8>, Failure> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => Failure::NotFound,
        _ => Failure::of_io(&error),
    };
    if card::metadata(fs, path).map_err(failed)?.is_none_or(|entry| entry.is_folder) {
        return Err(Failure::NotFound);
    }
    let mut file = fs.open(path).map_err(failed)?;
    let mut head = vec![0; usize::try_from(file.size()).map_or(HEAD_BYTES, |size| size.min(HEAD_BYTES))];
    read_exact_at(file.as_mut(), 0, &mut head).map_err(failed)?;
    Ok(head)
}

/// A settings file's text; empty before a first start.
fn settings(fs: &dyn Fs, path: &str) -> Result<String, Failure> {
    match read_capped(fs, path, SETTINGS_MAX_BYTES) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| Failure::InvalidData),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(Failure::of_io(&error)),
    }
}

/// Whether `path` is a whole program file.
fn has_program(fs: &dyn Fs, path: &str) -> Result<bool, Failure> {
    let found = card::metadata(fs, path).map_err(|error| Failure::of_io(&error))?;
    Ok(found.is_some_and(|entry| !entry.is_folder && entry.size >= PROGRAM_MIN_BYTES))
}

impl Handover {
    /// Removes stale codes, writes the marker, then the files.
    pub fn write(&self, fs: &dyn Fs) -> io::Result<()> {
        codes::remove(fs, &self.stale)?;
        if let Some((file, value)) = &self.put_back {
            write_whole(fs, AUTORUN_FILE, format!("{file}\n{value}\n").as_bytes())?;
        }
        self.writes.iter().try_for_each(|(path, text)| write_whole(fs, path, text.as_bytes()))
    }
}

/// Why the autorun value could not be put back.
enum Unrestored {
    /// The marker goes: its file is gone or unreadable.
    Dropped(io::Error),
    /// The marker stays, for the next start.
    Unwritten(io::Error),
}

/// Writes `old` back if the key still reads on.
fn restore(fs: &dyn Fs, file: &str, old: &str) -> Result<bool, Unrestored> {
    let text = read_capped(fs, file, SETTINGS_MAX_BYTES).map_err(Unrestored::Dropped)?;
    let text = String::from_utf8(text).map_err(|_| Unrestored::Dropped(Failure::InvalidData.invalid()))?;
    if ini::value(&text, SECTION, AUTORUN) != Some(ON) {
        return Ok(false);
    }
    let new = ini::with_keys(&text, SECTION, &[(AUTORUN, old)]);
    let new = new.ok_or_else(|| Unrestored::Dropped(Failure::InvalidData.invalid()))?;
    write_whole(fs, file, new.as_bytes()).map_err(Unrestored::Unwritten)?;
    Ok(true)
}

/// Puts back the autorun value a launch replaced.
pub fn put_back(fs: &dyn Fs) -> Option<Note> {
    let marker = match read_capped(fs, AUTORUN_FILE, MARKER_MAX_BYTES) {
        Ok(marker) => String::from_utf8(marker).unwrap_or_default(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => return Some(Note::autorun_not_restored(&error)),
    };
    let note = match marker.lines().collect::<Vec<_>>().as_slice() {
        [file, old] => match restore(fs, file, old) {
            Ok(is_done) => is_done.then(|| Note::autorun_restored(old)),
            Err(Unrestored::Unwritten(error)) => return Some(Note::autorun_not_restored(&error)),
            Err(Unrestored::Dropped(error)) => Some(Note::autorun_not_restored(&error)),
        },
        _ => Some(Note::autorun_not_restored(Failure::InvalidData)),
    };
    let removed = fs.remove_file(AUTORUN_FILE).err().map(|error| Note::autorun_not_restored(&error));
    note.or(removed)
}
