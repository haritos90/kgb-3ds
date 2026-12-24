//! The kept list of what a cut may leave unfinished.

use std::io;
use std::sync::{Arc, Mutex};

use super::{State, UploadClaim};
use crate::card::{self, BESIDE_FROM, Wrap, app_path};
use crate::failure::{Failure, Fault};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::state::asides::Asides;
use crate::state::{Note, Subject};
use crate::storage::{self, PARTS_FILE, Storage};

/// Most bytes the list holds.
const FILE_BYTES_MAX: u64 = 64 << 10;
/// Where a list that does not read goes.
const BAD_FILE: &str = app_path!("/parts-v1.bad");
/// Begins a folder's line.
const COPIES: &str = "copies ";
/// Begins an upload's; earlier builds listed its target alone.
const PART: &str = "part ";

/// The list, and the folders that copies land in now.
#[derive(Default)]
pub(in crate::state) struct PartList {
    /// None until the card's list is read.
    lines: Mutex<Option<Vec<String>>>,
    folders: Asides,
}

/// An upload's target, and how its part file is named.
fn upload_of(line: &str) -> (&str, Wrap) {
    line.strip_prefix(PART).map_or((line, Wrap::OldUpload), |target| (target, Wrap::Upload))
}

/// Whether a start may act on `line`.
fn is_listable(line: &str) -> bool {
    let folder = line.strip_prefix(COPIES);
    let path = folder.unwrap_or_else(|| upload_of(line).0);
    Storage::of(path) == Some(Storage::Sd)
        && (folder.is_some() || path != "/")
        && paths::normalize(path).as_deref() == Some(path)
        && !storage::is_undo(path)
}

/// The list's lines; none if damaged.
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
        Ok(Some(lines)) => return Ok(lines),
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
#[optimize(size)]
fn save(fs: &dyn Fs, lines: &[String]) -> io::Result<()> {
    if lines.is_empty() {
        return match fs.remove_file(PARTS_FILE) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        };
    }
    let text: String = lines.iter().flat_map(|line| [line.as_str(), "\n"]).collect();
    if text.len() as u64 > FILE_BYTES_MAX {
        return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
    }
    card::write_whole(fs, PARTS_FILE, text.as_bytes())
}

/// Removes the part file, never a folder of its name.
fn remove_part(fs: &dyn Fs, part: &str) -> io::Result<()> {
    if card::metadata(fs, part)?.is_some_and(|found| !found.is_folder) { fs.remove_file(part) } else { Ok(()) }
}

/// Copies that one job makes in one folder.
pub(crate) struct Copies<'a> {
    state: &'a State,
    sd: &'a dyn Fs,
    folder: String,
    /// Whether this job listed the folder.
    is_new: bool,
}

impl Copies<'_> {
    /// Forgets the folder once no copy there is unfinished.
    pub(crate) fn end(self, is_whole: bool) {
        if is_whole && self.is_new && !self.state.part_list.folders.has_other_active(&self.folder) {
            self.state.drop_line(self.sd, &format!("{COPIES}{}", self.folder));
        }
    }
}

impl Drop for Copies<'_> {
    fn drop(&mut self) {
        self.state.part_list.folders.leave_active(&self.folder);
    }
}

impl State {
    /// Edits the lines, read first; `edit` says whether to write.
    fn edit_parts(&self, sd: &dyn Fs, edit: impl FnOnce(&mut Vec<String>) -> bool) -> io::Result<()> {
        let mut held = self.part_list.lines.locked();
        let lines = match held.as_mut() {
            Some(lines) => lines,
            None => held.insert(read(sd, self)?),
        };
        if edit(lines) { save(sd, lines) } else { Ok(()) }
    }

    /// Adds `line` before the first byte; true when new.
    fn add_line(&self, sd: &dyn Fs, line: &str) -> bool {
        if !is_listable(line) {
            return false;
        }
        let mut is_new = false;
        let listed = self.edit_parts(sd, |lines| {
            is_new = !lines.iter().any(|listed| paths::is_same(listed, line));
            if is_new {
                lines.push(line.to_string());
            }
            is_new
        });
        self.log_err(listed, |cause| Note::create_failed(PARTS_FILE, cause));
        is_new
    }

    fn drop_line(&self, sd: &dyn Fs, line: &str) {
        if !is_listable(line) {
            return;
        }
        let dropped = self.edit_parts(sd, |lines| {
            let before = lines.len();
            lines.retain(|listed| !paths::is_same(listed, line));
            // While others wait, the next write drops this line.
            lines.is_empty() && before > 0
        });
        self.log_err(dropped, |cause| Note::remove_failed(PARTS_FILE, cause));
    }

    /// Lists `folder` before a job copies into it.
    pub(crate) fn copies_in<'a>(&'a self, sd: &'a dyn Fs, folder: &str) -> Copies<'a> {
        self.part_list.folders.enter_active(folder);
        let is_new = self.add_line(sd, &format!("{COPIES}{folder}"));
        Copies { state: self, sd, folder: folder.to_string(), is_new }
    }

    /// Removes the unfinished copies in `folder`; false when some stay.
    #[inline(never)]
    #[optimize(size)]
    fn clear_copies(&self, sd: &dyn Fs, folder: &str) -> bool {
        let mut spares = Vec::new();
        let listed = sd.list(folder, &mut |entry| {
            if card::is_spare(&entry.name) {
                spares.push(paths::join(folder, &entry.name));
            }
            true
        });
        match listed {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                self.log(Note::list_failed(folder, &error));
                return false;
            }
        }
        spares.retain(|spare| {
            self.log_err(card::remove_tree(sd, spare), |cause| Note::remove_failed(spare, cause)).is_none()
        });
        spares.is_empty()
    }

    /// Puts the old `aside` back on the emptied `path`.
    #[optimize(size)]
    pub(crate) fn put_back(&self, sd: &dyn Fs, aside: &str, path: &str) -> io::Result<()> {
        let mut listed = None;
        let read = self.edit_parts(sd, |lines| {
            let mut uploads = lines.iter().map(|line| upload_of(line));
            listed = uploads.find(|(target, _)| paths::is_same(target, path)).map(|(_, wrap)| wrap.around(path));
            false
        });
        self.log_err(read, |cause| Note::list_failed(PARTS_FILE, cause));
        // Only a whole upload sets an old aside.
        if let Some(part) = listed
            && card::metadata(sd, &part)?.is_some_and(|found| !found.is_folder)
        {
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

    /// Removes the parts and copies that an earlier run left.
    #[optimize(size)]
    pub fn sweep_parts(self: &Arc<Self>, sd: &dyn Fs) {
        let mut listed = Vec::new();
        let read = self.edit_parts(sd, |lines| {
            listed.clone_from(lines);
            false
        });
        self.log_err(read, |cause| Note::list_failed(PARTS_FILE, cause));
        let folders = &self.part_list.folders;
        for target in listed {
            if let Some(folder) = target.strip_prefix(COPIES) {
                // A copy of this run lists its folder again.
                if folders.try_enter_sweep(folder) {
                    if self.clear_copies(sd, folder) {
                        self.drop_line(sd, &target);
                    }
                    folders.leave_sweep(folder);
                }
                continue;
            }
            // An upload of this run removes or places its own.
            let (path, wrap) = upload_of(&target);
            let Some(_claim) = self.claim(path, None, false) else { continue };
            let part = wrap.around(path);
            if self.log_err(remove_part(sd, &part), |cause| Note::remove_failed(&part, cause)).is_some() {
                self.drop_line(sd, &target);
            }
        }
    }
}

impl UploadClaim {
    /// Lists the upload's part file, before its first byte.
    pub(crate) fn list_part(&self, sd: &dyn Fs) {
        self.state.add_line(sd, &format!("{PART}{}", self.path));
    }

    /// Forgets the part file, now placed or gone.
    pub(crate) fn unlist_part(&self, sd: &dyn Fs) {
        self.state.drop_line(sd, &format!("{PART}{}", self.path));
    }

    /// Removes `part` through `fs`, then its line on `sd`.
    pub(crate) fn drop_part(&self, fs: &dyn Fs, sd: &dyn Fs, part: &str) -> io::Result<()> {
        remove_part(fs, part)?;
        self.unlist_part(sd);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
