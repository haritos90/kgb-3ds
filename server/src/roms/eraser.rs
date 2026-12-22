//! How a removal's files leave the card.

use std::io;

use crate::failure::Failure;
use crate::platform::Fs;
use crate::state::{State, Transfer};
use crate::undo::{self, Deleting, Item, Keeping};

/// Files on their way out, as one undo entry.
pub(super) enum Eraser<'a> {
    /// What undo cannot keep goes forever.
    Any(Deleting<'a>),
    /// What undo cannot keep stays.
    Kept(Keeping<'a>),
}

impl<'a> Eraser<'a> {
    /// Fails before any change when undo cannot keep promised `items`.
    pub fn plan(fs: &'a dyn Fs, state: &'a State, items: Vec<Item>, is_kept_only: bool) -> io::Result<Eraser<'a>> {
        if !is_kept_only {
            return Ok(Eraser::Any(Deleting::plan(fs, state, items)));
        }
        let planned = Keeping::plan(fs, state, undo::limit_now(state), items)?;
        planned.map(Eraser::Kept).ok_or_else(|| Failure::UndoNeeded.io(io::ErrorKind::StorageFull))
    }

    /// Takes item `at`, the file at `path`.
    pub fn erase(&mut self, at: usize, path: &str) -> io::Result<()> {
        match self {
            Eraser::Any(deleting) => deleting.delete(at, path),
            Eraser::Kept(keeping) => keeping.store(at),
        }
    }

    /// Lists what was kept on `transfer`'s job.
    pub fn close(self, transfer: &Transfer) {
        match self {
            Eraser::Any(deleting) => deleting.close(transfer),
            Eraser::Kept(keeping) => keeping.close_logged(transfer),
        }
    }
}
