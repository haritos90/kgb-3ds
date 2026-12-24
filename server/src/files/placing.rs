//! Copies and moves into a folder, taken names as chosen.

use std::io;
use std::sync::Arc;

use super::copying::{copy_over, copy_source, crosses, move_across};
use super::replacing::{Arrival, Replacing, replace};
use super::{Job, hold, hold_move};
use crate::card::{self, BESIDE_FROM};
use crate::failure::Failure;
use crate::paths;
use crate::platform::Fs;
use crate::state::{State, Transfer, UploadClaim};
use crate::storage::{Clashes, OnClash};
use crate::undo::{Item, Room};

/// What a copy or move has finished so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Placed {
    /// Files copied whole.
    pub files: u64,
    /// Sources moved whole.
    pub moved: u64,
    pub clashes: Clashes,
}

/// Where a source lands, once its name was looked up.
enum Landing {
    /// On its own name, which is free.
    Free,
    /// Nowhere: it stays where it was.
    Skipped,
    /// On its own name; the old goes to undo.
    Over,
    /// Beside, at this numbered path.
    Beside(String),
}

/// Where `from` goes in `target`, by its own name.
pub(super) fn destination(from: &str, target: &str) -> String {
    paths::join(target, paths::name(from))
}

/// Whether placing `from` into `target` meets a taken name.
pub fn is_taken(fs: &dyn Fs, job: Job, from: &str, target: &str) -> bool {
    let to = destination(from, target);
    // A move onto itself is refused, not skipped.
    if paths::is_same(&to, from) { job == Job::Copy } else { fs.stat(&to).is_ok() }
}

/// A copy or move job placing its sources in turn.
pub(super) struct Placing<'a> {
    pub fs: &'a dyn Fs,
    pub state: &'a Arc<State>,
    pub job: Job,
    pub target: &'a str,
    pub on_clash: OnClash,
    pub transfer: &'a Transfer,
    /// The copies' room on the card.
    pub room: Option<&'a Room<'a>>,
    pub placed: Placed,
    /// Renames made, to move back.
    pub moves: Vec<Item>,
}

impl Placing<'_> {
    /// How `from` lands on `to`; refusals are errors.
    fn landing(&self, from: &str, to: &str, is_folder: bool) -> io::Result<Landing> {
        let is_itself = paths::is_same(to, from);
        let into_itself = || Failure::IntoItself.io(io::ErrorKind::InvalidInput);
        // Never a folder inside itself, nor a move onto itself.
        if paths::is_inside(from, to) || (is_itself && self.job != Job::Copy) {
            return Err(into_itself());
        }
        if !is_itself && card::metadata(self.fs, to)?.is_none() {
            return Ok(Landing::Free);
        }
        match self.on_clash {
            OnClash::Skip => Ok(Landing::Skipped),
            OnClash::Rename => card::free_beside(self.fs, to, is_folder, BESIDE_FROM).map(Landing::Beside),
            OnClash::Fail | OnClash::Replace if is_itself => Err(into_itself()),
            OnClash::Replace if self.job == Job::Copy => Ok(Landing::Over),
            // A move refuses between storages, and onto its own folder.
            OnClash::Replace if !crosses(from, self.target) && !paths::is_inside(to, from) => Ok(Landing::Over),
            OnClash::Fail | OnClash::Replace => Err(card::exists_already()),
        }
    }

    /// Copies or moves `from` into the target, counted.
    pub fn place(&mut self, from: &str) -> io::Result<()> {
        let to = destination(from, self.target);
        let dir = self.fs.stat(from).is_ok_and(|entry| entry.is_folder);
        match self.landing(from, &to, dir)? {
            Landing::Free => self.land(from, &to, dir),
            Landing::Skipped => {
                self.placed.clashes.skipped += 1;
                Ok(())
            }
            Landing::Over => {
                self.land_over(from, &to)?;
                self.placed.clashes.replaced += 1;
                Ok(())
            }
            Landing::Beside(beside) => {
                self.land(from, &beside, dir)?;
                self.placed.clashes.renamed += 1;
                Ok(())
            }
        }
    }

    /// Keeps uploads off what placing `from` on `to` changes.
    fn hold(&self, from: &str, to: &str) -> io::Result<(UploadClaim, Option<UploadClaim>)> {
        if self.job == Job::Move { hold_move(self.state, from, to) } else { Ok((hold(self.state, to)?, None)) }
    }

    /// Copies or moves `from` onto the free `to`.
    fn land(&mut self, from: &str, to: &str, is_folder: bool) -> io::Result<()> {
        let _held = self.hold(from, to)?;
        if self.job == Job::Copy {
            return copy_source(self.fs, self.room, from, to, Some(self.transfer), &mut self.placed.files);
        }
        let renames = !crosses(from, self.target);
        if renames {
            self.fs.rename(from, to)
        } else {
            move_across(self.fs, self.room, from, to, Some(self.transfer))
        }?;
        self.placed.moved += 1;
        self.transfer.record_move(from, to);
        if renames {
            self.moves.push(Item::moved(from, to, is_folder));
        }
        Ok(())
    }

    /// Lands `from` on the taken `to`; the old to undo.
    fn land_over(&mut self, from: &str, to: &str) -> io::Result<()> {
        let _held = self.hold(from, to)?;
        let (fs, state, transfer) = (self.fs, self.state, self.transfer);
        let at = Replacing { fs, card: Some(fs), state, transfer, moved_from: None };
        if self.job == Job::Copy {
            return copy_over(&at, self.room, from, to, &mut self.placed.files);
        }
        // The move is listed with the old, to undo together.
        replace(&Replacing { moved_from: Some(from), ..at }, to, Arrival::Renamed(from))?;
        self.placed.moved += 1;
        self.transfer.record_move(from, to);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
