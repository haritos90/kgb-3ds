//! Text files opened whole to edit, then saved over.

use std::io;
use std::sync::Arc;

use lang::Label;

use crate::card;
use crate::failure::{Failure, Fault};
use crate::files::{self, Arrival, Replacing};
use crate::paths;
use crate::platform::{Entry, Fs};
use crate::state::{Job, Kind, Note, Reach, State, Subject, Transfer};
use crate::storage::{self, Storage};
use crate::undo::{self, Seen};

/// The most bytes a file may hold to be edited.
pub const EDIT_CAP_BYTES: u64 = 64 << 10;
/// What starts a UTF-8 file that marks itself so.
pub(crate) const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";

/// A file read whole, ready to edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    /// Its text, the byte order mark left out.
    pub text: String,
    pub has_bom: bool,
    /// Its size and time as read.
    pub seen: Seen,
}

impl Opened {
    /// The most bytes its text may grow to.
    pub fn most_text(&self) -> usize {
        EDIT_CAP_BYTES as usize - if self.has_bom { BYTE_ORDER_MARK.len() } else { 0 }
    }
}

/// Why a file cannot be edited, as "Cannot edit" says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    TooLarge,
    /// Not UTF-8, or holds a NUL byte.
    NotText,
    /// The app's own settings file.
    OwnSettings,
    /// Another file the app rewrites as it runs.
    OwnFile,
    NandOff,
    /// Kept in the undo space, which only Undo changes.
    UndoSpace,
}

impl Refusal {
    /// The cause; `TooLarge` fills in the cap.
    pub fn cause(self) -> Label {
        match self {
            Refusal::TooLarge => Label::EditTooLarge,
            Refusal::NotText => Label::EditNotUtf8,
            Refusal::OwnSettings | Refusal::OwnFile => Label::EditOwnSettings,
            Refusal::NandOff => Label::EditNandOff,
            Refusal::UndoSpace => Label::EditUndoSpace,
        }
    }

    /// What can be done instead, where something can.
    pub fn way_out(self) -> Option<Label> {
        match self {
            Refusal::TooLarge | Refusal::NotText => Some(Label::EditOnComputer),
            Refusal::OwnSettings => Some(Label::EditInSettings),
            Refusal::OwnFile => None,
            Refusal::NandOff => Some(Label::EditEnableNand),
            Refusal::UndoSpace => Some(Label::EditRestoreFirst),
        }
    }

    /// What a save refused for it fails with.
    pub fn failure(self) -> Failure {
        match self {
            Refusal::TooLarge => Failure::TooLarge,
            Refusal::NotText => Failure::InvalidData,
            Refusal::OwnSettings | Refusal::OwnFile => Failure::KeptReadOnly,
            Refusal::NandOff => Failure::NandOff,
            Refusal::UndoSpace => Failure::UndoPrivate,
        }
    }
}

/// Why opening gave no text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotOpened {
    Refused(Refusal),
    /// Reading failed: the card, a missing file, a folder.
    Failed(Fault),
}

/// Why `path` may not be edited, before it is read.
pub fn refusal(state: &State, path: &str) -> Option<Refusal> {
    let is_nand_off = storage::is_on_nand(path) && !state.settings().has_nand_access();
    match () {
        () if storage::is_undo(path) => Some(Refusal::UndoSpace),
        () if storage::is_settings(path) => Some(Refusal::OwnSettings),
        () if storage::is_kept(path) => Some(Refusal::OwnFile),
        () if is_nand_off => Some(Refusal::NandOff),
        () => None,
    }
}

/// Whether a save keeps the old version for Undo.
pub fn keeps_old(state: &State, path: &str) -> bool {
    undo::limit_now(state) > 0 && undo::covers(path)
}

/// Whether an upload or job is at `path` now.
pub fn is_busy(state: &State, path: &str) -> bool {
    state.is_uploading_within(path) || state.holds_same(path) || is_in_job(state, path)
}

/// Whether a listed job names `path` or a folder above.
fn is_in_job(state: &State, path: &str) -> bool {
    let holds = |folder: &str| paths::is_same(folder, path) || paths::is_inside(folder, path);
    let touches = |job: &Job| match &job.subject {
        Subject::Path(at) => holds(at),
        Subject::InFolder { folder, .. } => holds(folder),
        _ => false,
    };
    state.with_transfers(|list| list.iter().any(|transfer| touches(transfer.job())))
}

/// A file's size and time, to tell a change by.
fn seen(entry: &Entry) -> Seen {
    Seen { size: entry.size, mtime: entry.mtime }
}

/// `path` read whole, if it is plain UTF-8 text.
pub fn open(fs: &dyn Fs, state: &State, path: &str) -> Result<Opened, NotOpened> {
    if let Some(refused) = refusal(state, path) {
        return Err(NotOpened::Refused(refused));
    }
    if let Some(why) = Storage::of(path).and_then(Storage::refusal) {
        return Err(NotOpened::Failed(why.into()));
    }
    let failed = |error: io::Error| NotOpened::Failed(Fault::of_io(&error));
    let found = fs.stat(path).map_err(failed)?;
    if found.is_folder {
        return Err(NotOpened::Failed(Failure::NotAFile.into()));
    }
    let mut bytes = card::read_capped(fs, path, EDIT_CAP_BYTES).map_err(|error| match Failure::carried(&error) {
        Some(Failure::TooLarge) => NotOpened::Refused(Refusal::TooLarge),
        _ => failed(error),
    })?;
    let has_bom = bytes.starts_with(BYTE_ORDER_MARK);
    if has_bom {
        bytes.drain(..BYTE_ORDER_MARK.len());
    }
    if bytes.contains(&0) {
        return Err(NotOpened::Refused(Refusal::NotText));
    }
    let text = String::from_utf8(bytes).map_err(|_| NotOpened::Refused(Refusal::NotText))?;
    Ok(Opened { text, has_bom, seen: seen(&found) })
}

/// What Save writes, and the file as last seen.
#[derive(Clone, Copy, Debug)]
pub struct Draft<'a> {
    pub path: &'a str,
    pub text: &'a str,
    pub has_bom: bool,
    pub seen: Seen,
    /// Who may cancel the save.
    pub reach: Reach,
}

impl Draft<'_> {
    fn mark(&self) -> &'static [u8] {
        if self.has_bom { BYTE_ORDER_MARK } else { &[] }
    }

    fn bytes(&self) -> u64 {
        (self.mark().len() + self.text.len()) as u64
    }

    /// Whether `path` holds exactly what this writes.
    fn is_on(&self, fs: &dyn Fs) -> bool {
        let read = card::read_capped(fs, self.path, EDIT_CAP_BYTES);
        read.is_ok_and(|bytes| bytes.strip_prefix(self.mark()) == Some(self.text.as_bytes()))
    }
}

/// Whether Save may write over a file changed meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over<'a> {
    /// Only the file as it was read.
    Unchanged,
    /// Only while the file holds these exact bytes.
    Expected(&'a [u8]),
    /// Whatever is there now, as Replace says.
    Changed,
}

/// What a save did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// Written; `undo` names the entry keeping the old version.
    Done { undo: Option<u32>, seen: Seen },
    /// Changed on the card since it was read, at `mtime`.
    Changed { mtime: Option<u64> },
}

/// Whether `path` on disk still matches `over` and `seen_before`.
fn is_unchanged(fs: &dyn Fs, path: &str, found: &Entry, seen_before: Seen, over: Over<'_>) -> Result<bool, Fault> {
    match over {
        Over::Changed => Ok(true),
        Over::Unchanged => Ok(seen(found) == seen_before),
        Over::Expected(expected) => {
            if found.size != expected.len() as u64 {
                return Ok(false);
            }
            match card::read_capped(fs, path, expected.len() as u64) {
                Ok(current) => Ok(current == expected),
                Err(error) if Failure::carried(&error) == Some(Failure::TooLarge) => Ok(false),
                Err(error) => Err(Fault::of_io(&error)),
            }
        }
    }
}

/// Writes `draft` through a part file; the old to undo.
pub fn save(fs: &dyn Fs, state: &Arc<State>, draft: &Draft, over: Over<'_>) -> Result<Saved, Fault> {
    let path = draft.path;
    if let Some(refused) = refusal(state, path) {
        return Err(refused.failure().into());
    }
    if let Some(why) = Storage::of(path).and_then(Storage::refusal) {
        return Err(why.into());
    }
    if draft.bytes() > EDIT_CAP_BYTES {
        return Err(Failure::TooLarge.into());
    }
    // A held upload's part file shares the name ours takes.
    let claim = state.claim(path, None, false).filter(|_| !state.holds(path));
    let _claim = claim.ok_or(Failure::UploadRunning)?;
    if is_in_job(state, path) {
        return Err(Failure::TransfersRunning.into());
    }
    let found = card::metadata(fs, path)?.ok_or(Failure::NotFound)?;
    if found.is_folder {
        return Err(Failure::NotAFile.into());
    }
    card::spares_fit(fs, path, &card::part_path(path), true)?;
    if !is_unchanged(fs, path, &found, draft.seen, over)? {
        return Ok(Saved::Changed { mtime: found.mtime });
    }
    let job = Job::new(Kind::Replace, Subject::Path(path.into()));
    let active = state.begin(job, draft.bytes(), draft.reach);
    let saved = write(fs, state, &active.transfer, draft).and_then(|()| {
        let written = card::metadata(fs, path)?.ok_or(Failure::NotFound)?;
        Ok(Saved::Done { undo: active.transfer.undo(), seen: seen(&written) })
    });
    match &saved {
        Ok(_) => {
            active.transfer.add_done(draft.bytes());
            state.log(Note::file_saved(path));
        }
        Err(fault) => state.log(Note::save_failed(path, fault.clone())),
    }
    active.close(&saved);
    saved
}

/// Removes a failed write's part file, never a folder.
fn drop_part(fs: &dyn Fs, path: &str) {
    let part = card::part_path(path);
    if card::metadata(fs, &part).is_ok_and(|left| left.is_some_and(|entry| !entry.is_folder)) {
        card::discard(fs, &part);
    }
}

/// The part file written, then put in the file's place.
fn write(fs: &dyn Fs, state: &State, transfer: &Transfer, draft: &Draft) -> Result<(), Fault> {
    let pieces = [draft.mark(), draft.text.as_bytes()];
    let part = card::write_part(fs, draft.path, &pieces).inspect_err(|_| drop_part(fs, draft.path))?;
    let at = Replacing { fs, card: Some(fs), state, transfer, moved_from: None };
    let Err(error) = files::replace(&at, draft.path, Arrival::Renamed(&part)) else { return Ok(()) };
    drop_part(fs, draft.path);
    // Landed, but the old could not be dropped: still saved.
    if draft.is_on(fs) { Ok(()) } else { Err(Fault::of_io(&error)) }
}

#[cfg(test)]
mod tests;
