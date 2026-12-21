//! Luma3DS's game-patching byte, read and changed in its settings file.

use std::sync::Arc;

use lang::Label;

use crate::card;
use crate::failure::{Failure, Fault};
use crate::platform::Fs;
use crate::roms::ini::luma;
use crate::state::{Reach, State};
use crate::text::edit::{self, Draft, NotOpened, Over, Saved};

/// The only settings file this reads or changes: the card's.
pub const CONFIG_PATH: &str = "/luma/config.ini";
/// The most bytes Luma3DS reads of it.
const CONFIG_BYTES_MAX: u64 = 0x2000 + 0x400 - 1;
const SECTION: &str = "boot";
const KEY: &str = "enable_game_patching";

/// Why the value cannot be told or changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Luma3DS did not say where its settings are kept.
    LocationUnknown,
    InternalMemory,
    MissingFile,
    EmptyFile,
    Nul,
    MissingSection,
    MissingKey,
    DuplicateKey,
    InvalidValue,
    /// A line Luma3DS would read another way.
    Malformed,
    /// Reading failed, or the file is past what Luma3DS reads.
    Unreadable(Failure),
    /// The file is not what was read.
    Changed,
}

impl Refusal {
    /// The cause, as "Not changed" says it.
    pub fn cause(self) -> Label {
        match self {
            Refusal::LocationUnknown => Label::LumaCauseLocationUnknown,
            Refusal::InternalMemory => Label::LumaCauseInternalMemory,
            Refusal::MissingFile => Label::LumaCauseFileMissing,
            Refusal::EmptyFile => Label::LumaCauseFileEmpty,
            Refusal::Nul => Label::LumaCauseFileNul,
            Refusal::MissingSection => Label::LumaCauseSectionMissing,
            Refusal::MissingKey => Label::LumaCauseKeyMissing,
            Refusal::DuplicateKey => Label::LumaCauseKeyTwice,
            Refusal::InvalidValue => Label::LumaCauseValueInvalid,
            Refusal::Malformed => Label::LumaCauseFileBroken,
            Refusal::Unreadable(failure) => failure.message_label(),
            Refusal::Changed => Failure::FileChanged.message_label(),
        }
    }
}

/// What the settings file saves, as last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GamePatching {
    /// The value, with the whole file it came from.
    Saved {
        is_on: bool,
        file: Vec<u8>,
    },
    Refused(Refusal),
}

impl Default for GamePatching {
    fn default() -> GamePatching {
        GamePatching::Refused(Refusal::LocationUnknown)
    }
}

impl GamePatching {
    pub fn is_on(&self) -> Option<bool> {
        match self {
            GamePatching::Saved { is_on, .. } => Some(*is_on),
            GamePatching::Refused(_) => None,
        }
    }

    pub fn refusal(&self) -> Option<Refusal> {
        match self {
            GamePatching::Saved { .. } => None,
            GamePatching::Refused(refusal) => Some(*refusal),
        }
    }
}

/// Why a change did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    Refused(Refusal),
    Failed(Fault),
}

impl From<Refusal> for SetError {
    fn from(refusal: Refusal) -> SetError {
        SetError::Refused(refusal)
    }
}

impl From<Fault> for SetError {
    fn from(fault: Fault) -> SetError {
        SetError::Failed(fault)
    }
}

/// The saved value and where its byte lies in `file`.
fn locate(file: &[u8]) -> Result<(bool, usize), Refusal> {
    if file.is_empty() {
        return Err(Refusal::EmptyFile);
    }
    if file.contains(&0) {
        return Err(Refusal::Nul);
    }
    let text = std::str::from_utf8(file).map_err(|_| Refusal::Unreadable(Failure::InvalidData))?;
    let all = luma::settings(text, SECTION).map_err(|_| Refusal::Malformed)?;
    let mut keyed = all.ok_or(Refusal::MissingSection)?.into_iter().filter(|setting| setting.name == KEY);
    let first = keyed.next().ok_or(Refusal::MissingKey)?;
    if keyed.next().is_some() {
        return Err(Refusal::DuplicateKey);
    }
    match first.value {
        "0" => Ok((false, first.at)),
        "1" => Ok((true, first.at)),
        _ => Err(Refusal::InvalidValue),
    }
}

/// The card's settings file, unless Luma3DS keeps them elsewhere.
pub fn read(fs: &dyn Fs, uses_sd: Option<bool>) -> GamePatching {
    let refused = GamePatching::Refused;
    match uses_sd {
        None => return refused(Refusal::LocationUnknown),
        Some(false) => return refused(Refusal::InternalMemory),
        Some(true) => {}
    }
    match card::read_capped(fs, CONFIG_PATH, CONFIG_BYTES_MAX) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => refused(Refusal::MissingFile),
        Err(error) => refused(Refusal::Unreadable(Failure::of_io(&error))),
        Ok(file) => locate(&file).map_or_else(refused, |(is_on, _)| GamePatching::Saved { is_on, file }),
    }
}

/// Changes one byte as the editor saves, then reads again.
pub fn set(fs: &dyn Fs, state: &Arc<State>, expected: &GamePatching, is_on: bool) -> Result<GamePatching, SetError> {
    let GamePatching::Saved { file, .. } = expected else {
        return Err(expected.refusal().unwrap_or(Refusal::LocationUnknown).into());
    };
    let (_, at) = locate(file)?;
    let opened = match edit::open(fs, state, CONFIG_PATH) {
        Ok(opened) => opened,
        Err(NotOpened::Refused(refusal)) => return Err(Refusal::Unreadable(refusal.failure()).into()),
        Err(NotOpened::Failed(fault)) => return Err(fault.into()),
    };
    let mark: &[u8] = if opened.has_bom { edit::BYTE_ORDER_MARK } else { &[] };
    if [mark, opened.text.as_bytes()].concat() != *file {
        return Err(Refusal::Changed.into());
    }
    let mut text = opened.text;
    let place = at - mark.len();
    text.replace_range(place..=place, if is_on { "1" } else { "0" });
    let draft =
        Draft { path: CONFIG_PATH, text: &text, has_bom: opened.has_bom, seen: opened.seen, reach: Reach::Anywhere };
    match edit::save(fs, state, &draft, Over::Expected(file))? {
        Saved::Changed { .. } => Err(Refusal::Changed.into()),
        Saved::Done { .. } => Ok(read(fs, Some(true))),
    }
}

#[cfg(test)]
mod tests;
