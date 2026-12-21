//! New contents landing on a path, the old kept.

use std::cell::Cell;
use std::io;

use super::asides;
use crate::card;
use crate::failure::Failure;
use crate::paths;
use crate::platform::Fs;
use crate::pump;
use crate::state::{Job, Kind as JobKind, Note, State, Subject, Transfer};
use crate::storage;
use crate::undo::{self, Item, Keeping, Kind};

/// Where a landing happens and what keeps the old.
pub(crate) struct Replacing<'a> {
    pub fs: &'a dyn Fs,
    /// Whose undo space keeps the old; none drops it.
    pub card: Option<&'a dyn Fs>,
    pub state: &'a State,
    pub transfer: &'a Transfer,
    /// Where a moved entry comes from, to move it back.
    pub moved_from: Option<&'a str>,
}

/// What lands on a path.
#[derive(Clone, Copy)]
pub(crate) enum Arrival<'a> {
    /// The entry at this path, renamed onto it.
    Renamed(&'a str),
    /// A new empty folder.
    Folder,
}

/// Removes a set-aside entry whole; no cancel stops it.
#[optimize(size)]
fn drop_old(fs: &dyn Fs, state: &State, old: &str) -> io::Result<()> {
    if !fs.stat(old)?.is_folder {
        return fs.remove_file(old);
    }
    let own = state.unlisted(Job::new(JobKind::Delete, Subject::Path(old.into())));
    super::delete(fs, None, state, old, &own)
}

/// The old entry at `path` as an undo item, weighed.
#[optimize(size)]
fn old_item(at: &Replacing, path: &str) -> io::Result<Option<Item>> {
    let Some(old) = card::metadata(at.fs, path)? else { return Ok(None) };
    let bytes = if old.is_folder { super::weigh(at.fs, at.state, path, at.transfer).bytes } else { old.size };
    Ok(Some(Item::stored(Kind::Replaced, path, old.is_folder, bytes)))
}

/// Lands with the old set aside; what stays is logged.
#[optimize(size)]
fn set_aside(at: &Replacing, path: &str, land: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let (fs, state) = (at.fs, at.state);
    let guard = asides::begin(at.card.unwrap_or(fs), state, path);
    let (landed, post_dropped) = (Cell::new(false), Cell::new(false));
    let land_tracked = || -> io::Result<()> {
        land()?;
        landed.set(true);
        Ok(())
    };
    let drop_logged = |old: &str| -> io::Result<()> {
        if landed.get() {
            guard.record_landed();
        }
        match drop_old(fs, state, old) {
            Ok(()) if landed.get() => post_dropped.set(true),
            Ok(()) => {}
            Err(error) => state.log(Note::remove_failed(old, &error)),
        }
        Ok(())
    };
    let stranded = |aside: &str, cause: io::Error| state.log(Note::replace_old_kept(path, aside, cause));
    let replaced = card::replace(fs, path, land_tracked, drop_logged, stranded);
    guard.finish(landed.get() && post_dropped.get());
    replaced
}

/// Lands `arrival` on `path`; the old goes to undo.
#[inline(never)]
#[optimize(size)]
pub(crate) fn replace(at: &Replacing, path: &str, arrival: Arrival) -> io::Result<()> {
    // Only the undo space's own code changes it.
    if storage::holds_undo(path) {
        return Err(Failure::UndoPrivate.io(io::ErrorKind::PermissionDenied));
    }
    let land = || match arrival {
        Arrival::Renamed(from) => at.fs.rename(from, path),
        Arrival::Folder => at.fs.mkdir(path),
    };
    let moved_item = |from: &str| Item::moved(from, path, at.fs.stat(from).is_ok_and(|entry| entry.is_folder));
    let moved: Vec<Item> = at.moved_from.map(moved_item).into_iter().collect();
    let old = old_item(at, path)?;
    // The last cancel heard: from here the item finishes.
    pump::stop_if_cancelled(at.transfer)?;
    let Some(old) = old else {
        land()?;
        note(at, moved);
        return Ok(());
    };
    let mut items = vec![old];
    items.extend(moved.iter().cloned());
    let what = || Subject::Name(paths::name(path).into());
    // Unkept, the old goes forever and the change goes ahead.
    let Some(mut keeping) = Keeping::plan_logged(at.card, at.state, items, what()) else {
        set_aside(at, path, land)?;
        note(at, moved);
        return Ok(());
    };
    if let Err(error) = keeping.store(0) {
        undo::not_kept(at.state, what(), &error);
        // Nothing stored: closing removes the planned entry.
        keeping.close_logged(at.transfer);
        set_aside(at, path, land)?;
        note(at, moved);
        return Ok(());
    }
    let landed = land();
    match &landed {
        Ok(()) if !moved.is_empty() => keeping.moved(1),
        Ok(()) => {}
        // Failing to come back, it stays listed in the space.
        Err(_) => {
            let kept = keeping.stored(0);
            at.state.log_err(keeping.put_back(0), |cause| Note::replace_old_kept(path, &kept, cause));
        }
    }
    keeping.close_logged(at.transfer);
    landed
}

/// Records moves made, to move back; failures are logged.
#[inline(never)]
#[optimize(size)]
pub(crate) fn note(at: &Replacing, moves: Vec<Item>) {
    let Some(card) = at.card.filter(|_| !moves.is_empty()) else { return };
    at.state.log_err(undo::note_moves(card, at.state, moves, Some(at.transfer)), Note::undo_save_failed);
}

#[cfg(test)]
mod tests;
