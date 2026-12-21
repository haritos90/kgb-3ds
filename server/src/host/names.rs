//! Names as the card holds them, independent of the host.

mod short;
mod table;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use table::{
    Dir, Slot, Table, allocate_slot, clear_short_names, dir_by_slots_mut, fill_short_names, find_index, is_taken,
    next_free_name, resolve_dir, resolve_dir_mut, resolve_dir_with_slots, resolve_existing, seed_dir,
};

use crate::failure::Failure;
use crate::lock::LockExt;
use crate::paths;

/// Default whole-path ceiling on the stand-in card, in UTF-16 units.
pub const DEFAULT_PATH_UNITS: usize = 260;

/// How a stand-in card compares file names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Folding {
    /// Folds ASCII letters only; non-ASCII letters stay distinct.
    #[default]
    Ascii,
    /// Folds Unicode case as `paths::is_same` does.
    Unicode,
}

impl Folding {
    pub(super) fn matches(self, first: &str, second: &str) -> bool {
        match self {
            Folding::Ascii => first.eq_ignore_ascii_case(second),
            Folding::Unicode => paths::is_same(first, second),
        }
    }
}

/// Stand-in card naming rules and per-directory virtual table.
pub(super) struct CardNames {
    folding: Folding,
    pub path_units: Option<usize>,
    short_names: bool,
    pub long_error: io::ErrorKind,
    table: Mutex<Table>,
}

impl CardNames {
    /// Builds a stand-in table seeded from any existing host tree.
    pub fn seed(root: &Path) -> Self {
        let folding = Folding::default();
        let short_names = true;
        let mut seeded = seed_dir(root);
        fill_short_names(&mut seeded, folding);
        Self {
            folding,
            path_units: Some(DEFAULT_PATH_UNITS),
            short_names,
            long_error: io::ErrorKind::InvalidFilename,
            table: Mutex::new(Table { root: seeded, next_slot: 0 }),
        }
    }

    pub fn set_folding(&mut self, folding: Folding) {
        if self.folding == folding {
            return;
        }
        self.folding = folding;
        if self.short_names {
            let mut table = self.table.locked();
            clear_short_names(&mut table.root);
            fill_short_names(&mut table.root, self.folding);
        }
    }

    pub fn set_short_names(&mut self, enabled: bool) {
        self.short_names = enabled;
        let mut table = self.table.locked();
        if enabled {
            fill_short_names(&mut table.root, self.folding);
        } else {
            clear_short_names(&mut table.root);
        }
    }

    /// Runs `work` on an existing path's host location.
    pub fn with_existing<T>(
        &self,
        root: &Path,
        within: &str,
        work: impl FnOnce(&Path) -> io::Result<T>,
    ) -> io::Result<T> {
        let parts = self.parse_parts(within)?;
        let table = self.table.locked();
        let (host_path, _) = resolve_existing(&table.root, root, &parts, self.folding, self.short_names)?;
        check_not_symlink(&host_path)?;
        work(&host_path)
    }

    /// Snapshots a folder's host path and slot-to-spelling map.
    pub fn list(&self, root: &Path, within: &str) -> io::Result<(PathBuf, HashMap<String, String>)> {
        let parts = self.parse_parts(within)?;
        let table = self.table.locked();
        let (host_path, dir) = resolve_dir(&table.root, root, &parts, self.folding, self.short_names)?;
        check_not_symlink(&host_path)?;
        let names = dir.entries.iter().map(|slot| (slot.host.clone(), slot.spelling.clone())).collect();
        Ok((host_path, names))
    }

    /// Creates or opens a file, registering new slots.
    pub fn create_file<T>(
        &self,
        root: &Path,
        within: &str,
        make: impl FnOnce(&Path) -> io::Result<T>,
    ) -> io::Result<T> {
        let parts = self.parse_parts(within)?;
        let Some((leaf, parent_parts)) = parts.split_last() else {
            return Err(io::ErrorKind::IsADirectory.into());
        };
        let mut guard = self.table.locked();
        let table = &mut *guard;
        let next_slot = &mut table.next_slot;
        let (parent_host, parent_dir) =
            resolve_dir_mut(&mut table.root, root, parent_parts, self.folding, self.short_names)?;
        if let Some(index) = find_index(parent_dir, leaf, self.folding, self.short_names) {
            let existing = &parent_dir.entries[index];
            if existing.children.is_some() {
                return Err(io::ErrorKind::IsADirectory.into());
            }
            let target = parent_host.join(&existing.host);
            check_not_symlink(&target)?;
            return make(&target);
        }
        let host = allocate_slot(next_slot, parent_dir, &parent_host);
        let target = parent_host.join(&host);
        let made = make(&target)?;
        let short = self.short_for(parent_dir, None, leaf);
        parent_dir.entries.push(Slot { spelling: (*leaf).to_string(), host, short, children: None });
        Ok(made)
    }

    /// Creates a folder at `within` when the name is free.
    pub fn mkdir(&self, root: &Path, within: &str) -> io::Result<()> {
        let parts = self.parse_parts(within)?;
        let Some((leaf, parent_parts)) = parts.split_last() else {
            return Err(io::ErrorKind::AlreadyExists.into());
        };
        let mut guard = self.table.locked();
        let table = &mut *guard;
        let next_slot = &mut table.next_slot;
        let (parent_host, parent_dir) =
            resolve_dir_mut(&mut table.root, root, parent_parts, self.folding, self.short_names)?;
        if find_index(parent_dir, leaf, self.folding, self.short_names).is_some() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let host = allocate_slot(next_slot, parent_dir, &parent_host);
        let target = parent_host.join(&host);
        fs::create_dir(&target)?;
        let short = self.short_for(parent_dir, None, leaf);
        parent_dir.entries.push(Slot { spelling: (*leaf).to_string(), host, short, children: Some(Dir::default()) });
        Ok(())
    }

    /// Removes one file and frees its name and short alias.
    pub fn remove_file(&self, root: &Path, within: &str) -> io::Result<()> {
        let parts = self.parse_parts(within)?;
        let Some((leaf, parent_parts)) = parts.split_last() else {
            return Err(io::ErrorKind::IsADirectory.into());
        };
        let mut table = self.table.locked();
        let (parent_host, parent_dir) =
            resolve_dir_mut(&mut table.root, root, parent_parts, self.folding, self.short_names)?;
        let Some(index) = find_index(parent_dir, leaf, self.folding, self.short_names) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        if parent_dir.entries[index].children.is_some() {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        let target = parent_host.join(&parent_dir.entries[index].host);
        fs::remove_file(&target)?;
        parent_dir.entries.remove(index);
        Ok(())
    }

    /// Removes a folder and its subtree from disk and table.
    pub fn remove_dir(&self, root: &Path, within: &str) -> io::Result<()> {
        let parts = self.parse_parts(within)?;
        let Some((leaf, parent_parts)) = parts.split_last() else {
            return Err(io::ErrorKind::PermissionDenied.into());
        };
        let mut table = self.table.locked();
        let (parent_host, parent_dir) =
            resolve_dir_mut(&mut table.root, root, parent_parts, self.folding, self.short_names)?;
        let Some(index) = find_index(parent_dir, leaf, self.folding, self.short_names) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        if parent_dir.entries[index].children.is_none() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let target = parent_host.join(&parent_dir.entries[index].host);
        fs::remove_dir_all(&target)?;
        parent_dir.entries.remove(index);
        Ok(())
    }

    /// Renames or respells a file or folder cleanly across parents.
    pub fn rename(&self, root: &Path, from_within: &str, to_within: &str) -> io::Result<()> {
        let from_parts = self.parse_parts(from_within)?;
        let to_parts = self.parse_parts(to_within)?;
        let Some((from_leaf, from_parent_parts)) = from_parts.split_last() else {
            return Err(Failure::InvalidPath.io(io::ErrorKind::InvalidInput));
        };
        let Some((to_leaf, to_parent_parts)) = to_parts.split_last() else {
            return Err(Failure::DestinationExists.io(io::ErrorKind::AlreadyExists));
        };
        let mut table = self.table.locked();
        let (from_parent_host, from_parent_slots, from_dir) =
            resolve_dir_with_slots(&table.root, root, from_parent_parts, self.folding, self.short_names)?;
        let Some(from_index) = find_index(from_dir, from_leaf, self.folding, self.short_names) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let from_slot = &from_dir.entries[from_index];
        let from_host = from_parent_host.join(&from_slot.host);
        let is_dir = from_slot.children.is_some();

        let (to_parent_host, to_parent_slots, to_dir) =
            resolve_dir_with_slots(&table.root, root, to_parent_parts, self.folding, self.short_names)?;
        if is_dir && to_parent_host.starts_with(&from_host) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let same_parent = from_parent_host == to_parent_host;
        let existing_to = find_index(to_dir, to_leaf, self.folding, self.short_names);
        if existing_to.is_some() && !(same_parent && existing_to == Some(from_index)) {
            return Err(Failure::DestinationExists.io(io::ErrorKind::AlreadyExists));
        }

        let skip = same_parent.then_some(from_index);
        let new_short = self.short_for(to_dir, skip, to_leaf);
        check_not_symlink(&from_host)?;
        if same_parent {
            let parent = dir_by_slots_mut(&mut table.root, &from_parent_slots)?;
            let slot = &mut parent.entries[from_index];
            slot.spelling = (*to_leaf).to_string();
            slot.short = new_short;
            return Ok(());
        }

        let new_host = next_free_name(table.next_slot, to_dir, &to_parent_host);
        let to_host = to_parent_host.join(&new_host.0);
        fs::rename(&from_host, &to_host)?;
        table.next_slot = new_host.1;
        let mut moved = dir_by_slots_mut(&mut table.root, &from_parent_slots)?.entries.remove(from_index);
        moved.spelling = (*to_leaf).to_string();
        moved.host = new_host.0;
        moved.short = new_short;
        dir_by_slots_mut(&mut table.root, &to_parent_slots)?.entries.push(moved);
        Ok(())
    }

    /// Validates limits and strips FAT trailing dots and spaces.
    fn parse_parts<'a>(&self, within: &'a str) -> io::Result<Vec<&'a str>> {
        if self.path_units.is_some_and(|most| paths::units(within) > most) {
            return Err(io::Error::from(self.long_error));
        }
        let mut parts = Vec::new();
        for raw in within.split('/').filter(|part| !part.is_empty()) {
            if !paths::fits(raw) {
                return Err(io::Error::from(self.long_error));
            }
            if raw.contains('\0') {
                return Err(Failure::InvalidPath.io(io::ErrorKind::InvalidInput));
            }
            let stripped = raw.trim_end_matches(['.', ' ']);
            if stripped.is_empty() {
                return Err(Failure::InvalidPath.io(io::ErrorKind::InvalidInput));
            }
            parts.push(stripped);
        }
        Ok(parts)
    }

    fn short_for(&self, dir: &Dir, skip: Option<usize>, leaf: &str) -> Option<String> {
        if !self.short_names || short::is_valid_8_3(leaf) {
            return None;
        }
        Some(short::generate(leaf, |candidate| is_taken(dir, skip, candidate, self.folding, self.short_names)))
    }
}

fn check_not_symlink(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(Failure::AccessDenied.io(io::ErrorKind::PermissionDenied));
    }
    Ok(())
}
