//! A script's changes to the card, undo included.

use std::collections::HashSet;
use std::io;
use std::sync::Arc;

use super::note::{Owned, Placed, every_file, folded};
use crate::card::{self, metadata};
use crate::failure::{Failure, Fault, Result};
use crate::files::{self, Arrival, Replacing};
use crate::paths;
use crate::platform::Fs;
use crate::state::{Job, Kind, Note, State, Subject, Transfer, UploadClaim};
use crate::undo::{self, Allowance, Item, Keeping, Kind as UndoKind, Seen};

/// The card as a run changes it.
pub struct Ground<'a> {
    pub fs: &'a dyn Fs,
    pub state: &'a Arc<State>,
    /// Shown nowhere, so that no cancel stops a change midway.
    quiet: Arc<Transfer>,
    app: &'a str,
    owned: &'a Owned<'a>,
    /// Asks whether files undo cannot keep may go.
    may_lose: &'a dyn Fn(Vec<String>) -> Result<bool>,
    /// Hears what will stand, before each change.
    coming: &'a dyn Fn(Placed),
}

/// Old files a change takes, kept or agreed to go.
struct Old<'a> {
    keeping: Option<Keeping<'a>>,
    /// Each item's place in the space; none goes for good.
    slots: Vec<Option<usize>>,
}

/// What a landing file meets, and how it looks.
struct Place {
    /// The old file's item.
    old: Option<usize>,
    coming: Seen,
}

fn refused(failure: Failure, path: &str) -> Fault {
    Fault { failure, detail: Some(path.into()) }
}

/// The folders that lead to the folder `path`, and itself.
fn folders_to(path: &str) -> Vec<&str> {
    let mut folders = Vec::new();
    for (at, _) in path.match_indices('/').skip(1) {
        let folder = &path[..at];
        if !folder.is_empty() && folder != "/" {
            folders.push(folder);
        }
    }
    if !path.is_empty() && path != "/" {
        folders.push(path);
    }
    folders
}

impl<'a> Ground<'a> {
    #[optimize(size)]
    pub fn new(
        fs: &'a dyn Fs,
        state: &'a Arc<State>,
        app: &'a str,
        owned: &'a Owned<'a>,
        may_lose: &'a dyn Fn(Vec<String>) -> Result<bool>,
        coming: &'a dyn Fn(Placed),
    ) -> Ground<'a> {
        let quiet = state.unlisted(Job::new(Kind::Install, Subject::Name(app.into())));
        Ground { fs, state, quiet, app, owned, may_lose, coming }
    }

    /// Holds `path` against uploads; refused while one writes there.
    fn claim(&self, path: &str) -> Result<UploadClaim> {
        let claim = self.state.claim(path, None, false).filter(|_| !self.state.holds_same(path));
        claim.ok_or_else(|| refused(Failure::UploadRunning, path))
    }

    /// Makes `path` and what leads to it, noting new folders.
    #[optimize(size)]
    fn make_folders(&self, path: &str, created: &mut Vec<String>) -> Result<()> {
        for folder in folders_to(path) {
            match metadata(self.fs, folder)? {
                Some(found) if found.is_folder => {}
                Some(_) => return Err(refused(Failure::NotAFolder, folder)),
                None => {
                    card::ensure_dir(self.fs, folder)?;
                    created.push(folder.into());
                }
            }
        }
        Ok(())
    }

    /// Whether `item` takes nothing but the app's own files.
    fn is_own(&self, item: &Item, placed: &Placed) -> bool {
        let is_own = |path: &str| self.owned.holds(self.fs, path, placed);
        if item.is_folder { every_file(self.fs, &item.path, is_own) } else { is_own(&item.path) }
    }

    /// Readies undo for `items`; asks before it loses others' files.
    #[optimize(size)]
    fn ready(&self, items: Vec<Item>, placed: &Placed) -> Result<Old<'a>> {
        let mut room = Allowance::now(self.fs, self.state).unwrap_or_else(|error| {
            undo::not_kept(self.state, Subject::Name(self.app.into()), &error);
            Allowance::default()
        });
        let (mut kept, mut slots, mut lost) = (Vec::new(), Vec::new(), Vec::new());
        for item in items {
            let is_kept = room.takes(&item);
            slots.push(is_kept.then_some(kept.len()));
            if is_kept {
                kept.push(item);
            } else if item.kind.is_stored() && !paths::is_junk(&item.path) && !self.is_own(&item, placed) {
                lost.push(item.path);
            }
        }
        if !lost.is_empty() && !(self.may_lose)(lost)? {
            return Err(Fault::cancelled());
        }
        if kept.is_empty() {
            return Ok(Old { keeping: None, slots });
        }
        let planned = Keeping::plan(self.fs, self.state, undo::limit_now(self.state), kept)?;
        Ok(Old { keeping: Some(planned.ok_or(Failure::UndoNeeded)?), slots })
    }

    /// Lists what undo kept.
    fn close(&self, old: Old<'_>) {
        if let Some(keeping) = old.keeping {
            keeping.close_logged(&self.quiet);
        }
    }

    /// Renames `from` onto `to`, whose old file is item `at`.
    #[optimize(size)]
    fn cover(&self, from: &str, to: &str, old: &mut Old<'_>, at: Option<usize>) -> Result<()> {
        let Some(at) = at else { return Ok(self.fs.rename(from, to)?) };
        let Some((slot, keeping)) = old.slots[at].zip(old.keeping.as_mut()) else {
            let at = Replacing { fs: self.fs, card: None, state: self.state, transfer: &self.quiet, moved_from: None };
            return Ok(files::replace(&at, to, Arrival::Renamed(from))?);
        };
        match keeping.store(slot) {
            // It left the card meanwhile: nothing to keep.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(self.fs.rename(from, to)?),
            stored => stored?,
        }
        self.fs.rename(from, to).map_err(|error| {
            // It stays listed in the space if this fails.
            let back = keeping.put_back(slot);
            self.state.log_err(back, |cause| Note::replace_old_kept(to, &keeping.stored(slot), cause));
            error.into()
        })
    }

    /// Refuses a folder that is or becomes a file.
    #[optimize(size)]
    fn check<'p>(&self, files: &HashSet<String>, needed: impl Iterator<Item = &'p str>) -> Result<()> {
        let mut seen = HashSet::new();
        for folder in needed.flat_map(folders_to) {
            let key = folded(folder);
            if files.contains(&key) {
                return Err(refused(Failure::ArchiveNameRefused, folder));
            }
            if seen.insert(key) && metadata(self.fs, folder)?.is_some_and(|found| !found.is_folder) {
                return Err(refused(Failure::NotAFolder, folder));
            }
        }
        Ok(())
    }

    /// Tells of files before they land.
    #[optimize(size)]
    fn announce<'p>(
        &self,
        files: impl Iterator<Item = (&'p String, &'p Place)>,
        folders: &'p [String],
        placed: &Placed,
    ) {
        let (mut coming, mut known) = (placed.clone(), HashSet::new());
        let mut needed: Vec<&str> = folders.iter().map(String::as_str).collect();
        let mut announced_files = Vec::new();
        for (path, place) in files {
            needed.extend(place.old.is_none().then(|| paths::parent(path)));
            announced_files.push((path.as_str(), place.old.is_some(), place.coming));
        }
        coming.announce_files(&announced_files);
        let mut announced_folders = Vec::new();
        for folder in needed.into_iter().flat_map(folders_to) {
            if known.insert(folded(folder)) && metadata(self.fs, folder).is_ok_and(|found| found.is_none()) {
                announced_folders.push(folder);
            }
        }
        coming.add_folders(&announced_folders);
        (self.coming)(coming);
    }

    /// Makes `folders`, then puts files at their paths.
    #[optimize(size)]
    pub fn land(&self, files: &[(String, String)], folders: &[String], placed: &mut Placed) -> Result<()> {
        // Two files for one path: the later one stays.
        let mut taken = HashSet::new();
        let last: Vec<bool> = files.iter().rev().map(|(_, to)| taken.insert(folded(to))).collect();
        let files = || files.iter().zip(last.iter().rev()).filter(|(_, is_last)| **is_last).map(|(file, _)| file);
        // Every refusal comes before the first change.
        self.check(&taken, files().map(|(_, to)| paths::parent(to)).chain(folders.iter().map(String::as_str)))?;
        let (mut items, mut places) = (Vec::new(), Vec::new());
        for (aside, to) in files() {
            let coming = Seen::of(&self.fs.stat(aside)?);
            let found = metadata(self.fs, to)?;
            if found.as_ref().is_some_and(|found| found.is_folder) {
                return Err(refused(Failure::DestinationIsFolder, to));
            }
            places.push(Place { old: found.as_ref().map(|_| items.len()), coming });
            items.extend(found.map(|found| Item::stored(UndoKind::Replaced, to, false, found.size)));
        }
        let mut old = self.ready(items, placed)?;
        self.announce(files().map(|(_, to)| to).zip(&places), folders, placed);
        let (mut landed_files, mut landed_folders) = (Vec::new(), Vec::new());
        let land = || {
            folders.iter().try_for_each(|folder| self.make_folders(folder, &mut landed_folders))?;
            let mut parents = HashSet::new();
            for ((aside, to), Place { old: at, coming }) in files().zip(places) {
                let parent = paths::parent(to);
                if parents.insert(parent) {
                    self.make_folders(parent, &mut landed_folders)?;
                }
                let _claim = self.claim(to)?;
                self.cover(aside, to, &mut old, at)?;
                // The card may give it another time as it lands.
                let landed = self.fs.stat(to).map_or(coming, |found| Seen::of(&found));
                landed_files.push((to.as_str(), at.is_some(), landed));
            }
            Ok(())
        };
        let landed = land();
        let folder_refs: Vec<&str> = landed_folders.iter().map(String::as_str).collect();
        placed.add_folders(&folder_refs);
        placed.add_files(&landed_files);
        self.close(old);
        landed
    }

    /// Deletes a file or a whole folder into undo.
    #[optimize(size)]
    pub fn delete(&self, path: &str, placed: &mut Placed) -> Result<()> {
        let found = metadata(self.fs, path)?.ok_or_else(|| refused(Failure::NotFound, path))?;
        let bytes = if found.is_folder { self.weigh(path) } else { found.size };
        let mut old = self.ready(vec![Item::stored(UndoKind::Deleted, path, found.is_folder, bytes)], placed)?;
        let _claim = self.claim(path)?;
        let deleted = match &mut old.keeping {
            Some(keeping) => keeping.store(0).map_err(Fault::from),
            None => Ok(files::delete(self.fs, None, self.state, path, &self.quiet)?),
        };
        self.close(old);
        deleted?;
        placed.forget(path);
        Ok(())
    }

    /// Bytes of all files in `folder`.
    fn weigh(&self, folder: &str) -> u64 {
        files::weigh_all(self.fs, self.state, std::iter::once(&folder.to_string()), &self.quiet).bytes
    }

    /// Deletes the file at `path`; a folder is refused.
    pub fn delete_file(&self, path: &str, placed: &mut Placed) -> Result<()> {
        if metadata(self.fs, path)?.is_some_and(|found| found.is_folder) {
            return Err(refused(Failure::NotAFile, path));
        }
        self.delete(path, placed)
    }

    /// Renames `from` to `to`, a file there kept for undo.
    #[optimize(size)]
    pub fn rename(&self, from: &str, to: &str, placed: &mut Placed) -> Result<()> {
        let found = metadata(self.fs, from)?.ok_or_else(|| refused(Failure::NotFound, from))?;
        if paths::is_same(from, to) {
            return Ok(());
        }
        if paths::is_inside(from, to) {
            return Err(refused(Failure::IntoItself, to));
        }
        self.check(&HashSet::new(), std::iter::once(paths::parent(to)))?;
        let covered = metadata(self.fs, to)?;
        if covered.as_ref().is_some_and(|old| old.is_folder || found.is_folder) {
            return Err(refused(Failure::DestinationExists, to));
        }
        let mut items = Vec::new();
        items.extend(covered.as_ref().map(|old| Item::stored(UndoKind::Replaced, to, false, old.size)));
        // A file this run made needs no way back.
        items.extend((!placed.is_new(from)).then(|| Item::moved(from, to, found.is_folder)));
        let mut old = self.ready(items, placed)?;
        let mut coming = placed.clone();
        coming.announce_move(from, to, covered.is_some(), found.is_folder);
        (self.coming)(coming);
        let mut created = Vec::new();
        let mut land = || {
            self.make_folders(paths::parent(to), &mut created)?;
            let (_from, _to) = (self.claim(from)?, self.claim(to)?);
            self.cover(from, to, &mut old, covered.as_ref().map(|_| 0))
        };
        let landed = land();
        let folder_refs: Vec<&str> = created.iter().map(String::as_str).collect();
        placed.add_folders(&folder_refs);
        let moved = old.slots.get(usize::from(covered.is_some())).copied().flatten();
        if let (Ok(()), Some(at), Some(keeping)) = (&landed, moved, &mut old.keeping) {
            keeping.moved(at);
        }
        self.close(old);
        landed?;
        placed.moved(from, to, covered.is_some(), found.is_folder);
        Ok(())
    }
}
