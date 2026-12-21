//! Cached undo summaries, readable without the undo lock.

use std::sync::Arc;

use super::State;
use crate::lock::LockExt;

/// One undo entry's fields for prompts and space checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoSummary {
    pub id: u32,
    pub paths: Vec<String>,
    pub folders: usize,
    pub bytes: u64,
    pub tickets: usize,
}

impl State {
    /// The undo entries last read or saved, if any.
    pub fn undo_snapshot(&self) -> Option<Arc<[UndoSummary]>> {
        self.undo_snapshot.locked().clone()
    }

    /// Publishes the undo entries after card work finishes.
    pub fn set_undo_snapshot(&self, entries: Vec<UndoSummary>) {
        *self.undo_snapshot.locked() = Some(Arc::from(entries));
    }
}
