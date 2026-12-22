//! Deletes that move their sources into the undo space.

use std::io;

use super::Weight;
use super::erase::{self, Eraser, Source, is_long};
use crate::failure::Failure;
use crate::platform::Fs;
use crate::state::{State, Subject, Transfer};
use crate::undo::{self, Item, Keeping, Kind};

/// Deletes a job's sources, kept when the space holds them.
pub(super) struct Remover<'a> {
    fs: &'a dyn Fs,
    state: &'a State,
    transfer: &'a Transfer,
    eraser: Eraser<'a>,
    /// Why the space takes nothing now, or what it keeps.
    keeping: Result<Option<Keeping<'a>>, Failure>,
    sources: Vec<Source>,
    /// Each source's item in the space; none is erased.
    slots: Vec<Option<usize>>,
    /// Sources the space cannot keep stay.
    is_kept_only: bool,
}

impl<'a> Remover<'a> {
    /// Weighs `paths`; plans what the space on `card` keeps.
    #[inline(never)]
    #[optimize(size)]
    pub fn new(
        fs: &'a dyn Fs,
        card: Option<&'a dyn Fs>,
        state: &'a State,
        paths: &[String],
        transfer: &'a Transfer,
    ) -> Self {
        let sources = erase::weigh_sources(fs, state, paths, transfer);
        let (mut items, mut slots) = (Vec::new(), vec![None; paths.len()]);
        for (i, (path, source)) in paths.iter().zip(&sources).enumerate() {
            if card.is_some() && undo::covers(path) {
                slots[i] = Some(items.len());
                items.push(Item::stored(Kind::Deleted, path, source.is_folder, source.weight.bytes));
            }
        }
        let what = undo::subject_of(&items);
        // Unkept, the sources go forever.
        let keeping = Keeping::plan_delete(card, state, items, what);
        if matches!(keeping, Ok(None)) {
            slots.fill(None);
        }
        let (mut erased, mut all) = (Weight::default(), Weight::default());
        for (source, slot) in sources.iter().zip(&slots) {
            all = all + source.weight;
            if slot.is_none() {
                erased = erased + source.weight;
            }
        }
        let eraser = Eraser::new(transfer, erased);
        transfer.set_items(all.items, sources.iter().any(|source| source.is_folder));
        if is_long(erased) {
            transfer.set_long(true);
        }
        transfer.set_total(eraser.total(all));
        transfer.set_counts_items(!eraser.is_counting_bytes());
        Remover { fs, state, transfer, eraser, keeping, sources, slots, is_kept_only: false }
    }

    /// Like `new`; what the space cannot keep stays.
    pub fn kept_only(fs: &'a dyn Fs, state: &'a State, paths: &[String], transfer: &'a Transfer) -> Self {
        Remover { is_kept_only: true, ..Remover::new(fs, Some(fs), state, paths, transfer) }
    }

    /// Deletes source `i`; returns true when it was a folder.
    #[optimize(size)]
    pub fn remove(&mut self, i: usize, path: &str) -> io::Result<bool> {
        let (at, keeping) = match (self.slots[i], &mut self.keeping) {
            (Some(at), Ok(Some(keeping))) => (at, keeping),
            (Some(_), Err(failure)) => return Err(failure.io(io::ErrorKind::Other)),
            _ if self.is_kept_only => return Err(Failure::UndoNeeded.io(io::ErrorKind::StorageFull)),
            _ => return self.eraser.erase(self.fs, path),
        };
        crate::pump::stop_if_cancelled(self.transfer)?;
        match keeping.store(at) {
            Ok(()) => {
                self.eraser.skip(self.sources[i].weight);
                Ok(self.sources[i].is_folder)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound || self.is_kept_only => Err(error),
            Err(error) => {
                undo::delete_unkept(self.state, Subject::Name(crate::paths::name(path).into()), error)?;
                self.eraser.erase(self.fs, path)
            }
        }
    }

    /// Lists what was kept; the job gets its entry.
    #[optimize(size)]
    pub fn close(self) {
        let Ok(Some(keeping)) = self.keeping else { return };
        keeping.close_logged(self.transfer);
    }
}
