//! A script's changes to the card, undo included.

use std::collections::HashSet;
use std::sync::Arc;

use super::note::{Placed, folded};
use crate::card::{self, metadata};
use crate::failure::{Failure, Fault, Result};
use crate::files::{self, Arrival, Replacing};
use crate::paths;
use crate::platform::Fs;
use crate::state::{Job, Kind, Note, State, Subject, Transfer, UploadClaim};
use crate::undo::{self, Item, Keeping, Kind as UndoKind};

/// The card as a run changes it.
pub struct Ground<'a> {
    pub fs: &'a dyn Fs,
    pub state: &'a Arc<State>,
    /// Shown nowhere, so that no cancel stops a change midway.
    quiet: Arc<Transfer>,
    app: &'a str,
}

fn refused(failure: Failure, path: &str) -> Fault {
    Fault { failure, detail: Some(path.into()) }
}

impl<'a> Ground<'a> {
    pub fn new(fs: &'a dyn Fs, state: &'a Arc<State>, app: &'a str) -> Ground<'a> {
        let quiet = state.unlisted(Job::new(Kind::Install, Subject::Name(app.into())));
        Ground { fs, state, quiet, app }
    }

    /// Holds `path` against uploads; refused while one writes there.
    fn claim(&self, path: &str) -> Result<UploadClaim> {
        let claim = self.state.claim(path, None, false).filter(|_| !self.state.holds_same(path));
        claim.ok_or_else(|| refused(Failure::UploadRunning, path))
    }

    /// Makes `path` and what leads to it, noting new folders.
    pub fn make_folders(&self, path: &str, placed: &mut Placed) -> Result<()> {
        let ends = path.match_indices('/').skip(1).map(|(at, _)| at).chain([path.len()]);
        for folder in ends.map(|end| &path[..end]).filter(|folder| !folder.is_empty() && *folder != "/") {
            match metadata(self.fs, folder)? {
                Some(found) if found.is_folder => {}
                Some(_) => return Err(refused(Failure::NotAFolder, folder)),
                None => {
                    card::ensure_dir(self.fs, folder)?;
                    placed.add_folder(folder);
                }
            }
        }
        Ok(())
    }

    /// Puts files at their paths: `files` holds aside and path.
    pub fn land(&self, files: &[(String, String)], placed: &mut Placed) -> Result<()> {
        // Two files for one path: the later one stays.
        let mut taken = HashSet::new();
        let last: Vec<bool> = files.iter().rev().map(|(_, to)| taken.insert(folded(to))).collect();
        let files = || files.iter().zip(last.iter().rev()).filter(|(_, is_last)| **is_last).map(|(file, _)| file);
        // Every refusal comes before the first change.
        let (mut parents, mut old) = (HashSet::new(), Vec::new());
        for (_, to) in files() {
            let parent = paths::parent(to);
            if parents.insert(folded(parent)) {
                self.make_folders(parent, placed)?;
            }
            let found = metadata(self.fs, to)?;
            if found.as_ref().is_some_and(|found| found.is_folder) {
                return Err(refused(Failure::DestinationIsFolder, to));
            }
            old.push(found.map(|found| found.size));
        }
        let kept = |((_, to), size): (&(String, String), &Option<u64>)| {
            size.map(|size| Item::stored(UndoKind::Replaced, to, false, size))
        };
        let items: Vec<Item> = files().zip(&old).filter_map(kept).collect();
        let mut keeping = if items.is_empty() {
            None
        } else {
            Keeping::plan_logged(Some(self.fs), self.state, items, Subject::Name(self.app.into()))
        };
        let (mut at, mut landed) = (0, Ok(()));
        for ((aside, to), size) in files().zip(&old) {
            landed = self.claim(to).and_then(|_claim| self.land_one(aside, to, size.is_some(), &mut keeping, at));
            if landed.is_err() {
                break;
            }
            at += usize::from(size.is_some());
            placed.add_file(to, size.is_some());
        }
        if let Some(keeping) = keeping {
            keeping.close_logged(&self.quiet);
        }
        landed
    }

    /// Lands one file; `keeping` holds the old as `at`.
    fn land_one(
        &self,
        aside: &str,
        to: &str,
        is_replacing: bool,
        keeping: &mut Option<Keeping<'_>>,
        at: usize,
    ) -> Result<()> {
        if !is_replacing {
            return Ok(self.fs.rename(aside, to)?);
        }
        if let Some(keeping) = keeping {
            match keeping.store(at) {
                Ok(()) => {
                    return self.fs.rename(aside, to).map_err(|error| {
                        // It stays listed in the space if this fails.
                        let back = keeping.put_back(at);
                        self.state.log_err(back, |cause| Note::replace_old_kept(to, &keeping.stored(at), cause));
                        error.into()
                    });
                }
                Err(error) => undo::not_kept(self.state, Subject::Name(self.app.into()), &error),
            }
        }
        // Without room for undo, the old goes for good.
        let at = Replacing { fs: self.fs, card: None, state: self.state, transfer: &self.quiet, moved_from: None };
        Ok(files::replace(&at, to, Arrival::Renamed(aside))?)
    }

    /// Deletes a file or a whole folder into undo.
    pub fn delete(&self, path: &str, placed: &mut Placed) -> Result<()> {
        let _claim = self.claim(path)?;
        files::delete(self.fs, Some(self.fs), self.state, path, &self.quiet)?;
        placed.forget(path);
        Ok(())
    }

    /// Deletes the file at `path`; a folder is refused.
    pub fn delete_file(&self, path: &str, placed: &mut Placed) -> Result<()> {
        if metadata(self.fs, path)?.is_some_and(|found| found.is_folder) {
            return Err(refused(Failure::NotAFile, path));
        }
        self.delete(path, placed)
    }

    /// Renames `from` to `to`, a file there kept for undo.
    pub fn rename(&self, from: &str, to: &str, placed: &mut Placed) -> Result<()> {
        let found = metadata(self.fs, from)?.ok_or_else(|| refused(Failure::NotFound, from))?;
        if paths::is_same(from, to) {
            return Ok(());
        }
        if paths::is_inside(from, to) {
            return Err(refused(Failure::IntoItself, to));
        }
        self.make_folders(paths::parent(to), placed)?;
        let old = metadata(self.fs, to)?;
        if old.as_ref().is_some_and(|old| old.is_folder || found.is_folder) {
            return Err(refused(Failure::DestinationExists, to));
        }
        let (_from, _to) = (self.claim(from)?, self.claim(to)?);
        // A file this run made needs no way back.
        let moved_from = (!placed.is_new(from)).then_some(from);
        let (fs, state, transfer) = (self.fs, self.state, &self.quiet);
        let at = Replacing { fs, card: Some(fs), state, transfer, moved_from };
        files::replace(&at, to, Arrival::Renamed(from))?;
        placed.moved(from, to, old.is_some(), found.is_folder);
        Ok(())
    }
}
