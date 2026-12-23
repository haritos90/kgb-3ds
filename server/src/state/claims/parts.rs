//! The kept list of upload part files on the card.

use std::io;
use std::sync::{Arc, Mutex};

use super::{State, UploadClaim};
use crate::card::{self, BESIDE_FROM, Wrap, app_path};
use crate::failure::{Failure, Fault};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::state::{Note, Subject};
use crate::storage::{self, PARTS_FILE, Storage};

/// Most bytes the list holds.
const FILE_BYTES_MAX: u64 = 64 << 10;
/// Where a list that does not read goes.
const BAD_FILE: &str = app_path!("/parts-v1.bad");

/// Upload targets whose part file may be on the card.
#[derive(Default)]
pub(in crate::state) struct PartList {
    /// None until the card's list is read.
    targets: Mutex<Option<Vec<String>>>,
}

/// Whether a start may remove the part beside `path`.
fn is_listable(path: &str) -> bool {
    Storage::of(path) == Some(Storage::Sd)
        && path != "/"
        && paths::normalize(path).as_deref() == Some(path)
        && !storage::is_undo(path)
}

/// The list's targets, a line each; none if damaged.
fn parse(bytes: &[u8]) -> Option<Vec<String>> {
    let lines = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?.split('\n');
    lines.map(|line| is_listable(line).then(|| line.to_string())).collect()
}

/// The card's list; one that does not read goes aside.
#[inline(never)]
fn read(fs: &dyn Fs, state: &State) -> io::Result<Vec<String>> {
    if card::put_back(fs, PARTS_FILE)?.is_none() {
        return Ok(Vec::new());
    }
    let cause = match card::read_capped(fs, PARTS_FILE, FILE_BYTES_MAX).map(|bytes| parse(&bytes)) {
        Ok(Some(targets)) => return Ok(targets),
        Ok(None) => Failure::InvalidData.into(),
        Err(error) => Fault::of_io(&error),
    };
    state.log(Note::list_failed(PARTS_FILE, cause));
    if card::metadata(fs, BAD_FILE)?.is_some() {
        card::remove(fs, BAD_FILE)?;
    }
    fs.rename(PARTS_FILE, BAD_FILE)?;
    state.log(Note::renamed(BAD_FILE));
    Ok(Vec::new())
}

/// Writes the list; an empty one leaves no file.
#[inline(never)]
fn save(fs: &dyn Fs, targets: &[String]) -> io::Result<()> {
    if targets.is_empty() {
        return match fs.remove_file(PARTS_FILE) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        };
    }
    let text: String = targets.iter().flat_map(|target| [target.as_str(), "\n"]).collect();
    if text.len() as u64 > FILE_BYTES_MAX {
        return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
    }
    card::write_whole(fs, PARTS_FILE, text.as_bytes())
}

impl State {
    /// Edits the targets, read first; `edit` says whether to write.
    fn edit_parts(&self, sd: &dyn Fs, edit: impl FnOnce(&mut Vec<String>) -> bool) -> io::Result<()> {
        let mut held = self.part_list.targets.locked();
        let targets = match held.as_mut() {
            Some(targets) => targets,
            None => held.insert(read(sd, self)?),
        };
        if edit(targets) { save(sd, targets) } else { Ok(()) }
    }

    /// Puts the old `aside` back on the emptied `path`.
    pub(crate) fn put_back(&self, sd: &dyn Fs, aside: &str, path: &str) -> io::Result<()> {
        let part = Wrap::Upload.around(path);
        let mut is_listed = false;
        let read = self.edit_parts(sd, |targets| {
            is_listed = targets.iter().any(|target| paths::is_same(target, path));
            false
        });
        self.log_err(read, |cause| Note::list_failed(PARTS_FILE, cause));
        // Only a whole upload sets an old aside.
        if is_listed && card::metadata(sd, &part)?.is_some_and(|found| !found.is_folder) {
            self.log_err(self.put_beside(sd, &part, path), |cause| Note::rename_failed(&part, cause));
        }
        sd.rename(aside, path)?;
        self.log(Note::undo_restored(Subject::Path(path.into())));
        Ok(())
    }

    /// Gives `from` the first free numbered name beside `path`.
    pub(crate) fn put_beside(&self, sd: &dyn Fs, from: &str, path: &str) -> io::Result<()> {
        let beside = card::free_beside(sd, path, sd.stat(from)?.is_folder, BESIDE_FROM)?;
        sd.rename(from, &beside)?;
        self.log(Note::renamed(&beside));
        Ok(())
    }

    /// Removes the part files that an earlier run left.
    pub fn sweep_parts(self: &Arc<Self>, sd: &dyn Fs) {
        let mut listed = Vec::new();
        let read = self.edit_parts(sd, |targets| {
            listed.clone_from(targets);
            false
        });
        self.log_err(read, |cause| Note::list_failed(PARTS_FILE, cause));
        for target in listed {
            // An upload of this run removes or places its own.
            let Some(claim) = self.claim(&target, None, false) else { continue };
            let part = Wrap::Upload.around(&target);
            self.log_err(claim.drop_part(sd, sd, &part), |cause| Note::remove_failed(&part, cause));
        }
    }
}

impl UploadClaim {
    /// Lists the upload's part file, before its first byte.
    pub(crate) fn list_part(&self, sd: &dyn Fs) {
        if !is_listable(&self.path) {
            return;
        }
        let listed = self.state.edit_parts(sd, |targets| {
            let is_new = !targets.iter().any(|target| paths::is_same(target, &self.path));
            if is_new {
                targets.push(self.path.clone());
            }
            is_new
        });
        self.state.log_err(listed, |cause| Note::create_failed(PARTS_FILE, cause));
    }

    /// Forgets the part file, now placed or gone.
    pub(crate) fn unlist_part(&self, sd: &dyn Fs) {
        if !is_listable(&self.path) {
            return;
        }
        let unlisted = self.state.edit_parts(sd, |targets| {
            let before = targets.len();
            targets.retain(|target| !paths::is_same(target, &self.path));
            // While others wait, the next write drops this line.
            targets.is_empty() && before > 0
        });
        self.state.log_err(unlisted, |cause| Note::remove_failed(PARTS_FILE, cause));
    }

    /// Removes `part` through `fs`, then its line on `sd`.
    pub(crate) fn drop_part(&self, fs: &dyn Fs, sd: &dyn Fs, part: &str) -> io::Result<()> {
        if card::metadata(fs, part)?.is_some_and(|found| !found.is_folder) {
            fs.remove_file(part)?;
        }
        self.unlist_part(sd);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
