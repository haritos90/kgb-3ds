//! Game mods Luma3DS loads, a folder per title.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;

use super::uninstall::{Removal, uninstall};
use super::unused::Uses;
use crate::card;
use crate::files::{self, Job as FileJob};
use crate::paths;
use crate::platform::{Fs, Titles};
use crate::state::{Job, Kind, Reach, State, Subject};
use crate::storage::OnClash;
use crate::title_id;
use crate::undo::{self, Item, Kind as UndoKind};

/// Where Luma3DS looks for each game's mods.
pub const MODS_FOLDER: &str = "/luma/titles";
/// Folder levels a mods folder's size counts.
const DEPTH_MAX: usize = 16;

/// One game's mods folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mods {
    pub title: u64,
    /// Its name as the card spells it.
    pub path: String,
    pub bytes: u64,
}

/// Whether `path` is a mods folder named by title ID.
fn is_mods_path(path: &str) -> bool {
    paths::is_same(paths::parent(path), MODS_FOLDER) && title_id::parse(paths::name(path)).is_some()
}

/// Every folder named by a title ID, sized; slow.
pub fn scan(fs: &dyn Fs) -> io::Result<Vec<Mods>> {
    let mut found = Vec::new();
    let listed = fs.list(MODS_FOLDER, &mut |entry| {
        if let Some(title) = title_id::parse(&entry.name).filter(|_| entry.is_folder) {
            found.push((title, paths::join(MODS_FOLDER, &entry.name)));
        }
        found.len() < card::FOLDER_ENTRIES_MAX
    });
    match listed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        listed => listed?,
    }
    let sized =
        |(title, path): (u64, String)| Mods { title, bytes: card::tree_bytes(fs, &path, DEPTH_MAX).unwrap_or(0), path };
    let mut all: Vec<Mods> = found.into_iter().map(sized).collect();
    all.sort_unstable_by_key(|mods| mods.title);
    Ok(all)
}

/// Folders of games neither installed nor inserted; never system ones.
pub fn unused(system: &dyn Titles, found: &[Mods]) -> io::Result<Vec<Mods>> {
    let uses = Uses::read(system)?;
    let is_unused = |mods: &&Mods| !title_id::is_system(mods.title) && !uses.has_game(system, mods.title);
    Ok(found.iter().filter(is_unused).cloned().collect())
}

/// Whether the undo space would keep all of `folders` now.
pub fn undo_keeps(state: &State, folders: &[Mods]) -> bool {
    let item = |mods: &Mods| Item::stored(UndoKind::Deleted, &mods.path, true, mods.bytes);
    undo::would_keep(undo::limit_now(state), &folders.iter().map(item).collect::<Vec<_>>())
}

/// Deletes mods `folders` as one job, keeping a promised Undo.
pub fn remove(fs: &dyn Fs, state: &Arc<State>, folders: &[String], is_undo_promised: bool) {
    let folders: Vec<String> = folders.iter().filter(|path| is_mods_path(path)).cloned().collect();
    if folders.is_empty() {
        return;
    }
    let active = state.begin(Job::new(Kind::Delete, Subject::UnusedMods), 0, Reach::Anywhere);
    if is_undo_promised {
        files::delete_kept(active, fs, state, &folders);
    } else {
        files::run_as(active, fs, state, FileJob::Delete, &folders, "", OnClash::Fail);
    }
}

/// Uninstalls `parts`; once they are gone, deletes `mods` too.
pub fn uninstall_with(
    system: &dyn Titles,
    fs: &dyn Fs,
    state: &Arc<State>,
    name: &str,
    parts: &[Removal],
    mods: Option<&str>,
) -> io::Result<()> {
    if !parts.is_empty() {
        uninstall(system, state, name, parts)?;
    }
    let is_gone = |part: &Removal| system.installed_version(part.id, part.media).is_none();
    let is_there = |path: &&str| fs.stat(path).is_ok_and(|entry| entry.is_folder);
    if let Some(path) = mods.filter(|path| is_mods_path(path) && is_there(path) && parts.iter().all(is_gone)) {
        let sources = [path.to_string()];
        files::delete_kept(files::begin(state, FileJob::Delete, &sources, Reach::Anywhere), fs, state, &sources);
    }
    Ok(())
}
