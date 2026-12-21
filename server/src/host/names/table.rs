//! Per-directory virtual table and host-slot resolution.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Folding, short};

/// Virtual directory entries keyed per parent folder.
#[derive(Default)]
pub(super) struct Dir {
    pub entries: Vec<Slot>,
}

/// One file or folder inside a virtual directory.
pub(super) struct Slot {
    /// Card-visible spelling with trailing dots and spaces stripped.
    pub spelling: String,
    /// Opaque or seeded host filename on disk.
    pub host: String,
    /// Uppercase 8.3 alias when needed and enabled.
    pub short: Option<String>,
    /// Child table when this slot is a folder.
    pub children: Option<Dir>,
}

/// Mutable directory tree guarded by one mutex.
#[derive(Default)]
pub(super) struct Table {
    pub root: Dir,
    pub next_slot: u64,
}

pub(super) fn find_index(dir: &Dir, wanted: &str, folding: Folding, short_names: bool) -> Option<usize> {
    dir.entries.iter().position(|slot| matches_slot(slot, wanted, folding, short_names))
}

fn matches_slot(slot: &Slot, wanted: &str, folding: Folding, short_names: bool) -> bool {
    folding.matches(&slot.spelling, wanted)
        || (short_names && slot.short.as_deref().is_some_and(|alias| alias.eq_ignore_ascii_case(wanted)))
}

pub(super) fn is_taken(dir: &Dir, skip: Option<usize>, candidate: &str, folding: Folding, short_names: bool) -> bool {
    dir.entries
        .iter()
        .enumerate()
        .any(|(index, slot)| Some(index) != skip && matches_slot(slot, candidate, folding, short_names))
}

/// Returns `(slot_name, updated_counter)` avoiding table and disk collisions.
pub(super) fn next_free_name(mut counter: u64, dir: &Dir, parent_host: &Path) -> (String, u64) {
    loop {
        let name = format!("e-{counter}");
        counter += 1;
        let in_table = dir.entries.iter().any(|slot| slot.host.eq_ignore_ascii_case(&name));
        let on_disk = match fs::symlink_metadata(parent_host.join(&name)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Ok(_) | Err(_) => true,
        };
        if !in_table && !on_disk {
            return (name, counter);
        }
    }
}

pub(super) fn allocate_slot(counter: &mut u64, dir: &Dir, parent_host: &Path) -> String {
    let (name, updated) = next_free_name(*counter, dir, parent_host);
    *counter = updated;
    name
}

pub(super) fn resolve_existing<'a>(
    root_dir: &'a Dir,
    root: &Path,
    parts: &[&str],
    folding: Folding,
    short_names: bool,
) -> io::Result<(PathBuf, Option<&'a Dir>)> {
    let mut path = root.to_path_buf();
    let mut current = Some(root_dir);
    for part in parts {
        let Some(dir) = current else {
            return Err(io::ErrorKind::NotADirectory.into());
        };
        let Some(index) = find_index(dir, part, folding, short_names) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let slot = &dir.entries[index];
        path.push(&slot.host);
        current = slot.children.as_ref();
    }
    Ok((path, current))
}

pub(super) fn resolve_dir<'a>(
    root_dir: &'a Dir,
    root: &Path,
    parts: &[&str],
    folding: Folding,
    short_names: bool,
) -> io::Result<(PathBuf, &'a Dir)> {
    let (path, dir) = resolve_existing(root_dir, root, parts, folding, short_names)?;
    let Some(dir) = dir else {
        return Err(io::ErrorKind::NotADirectory.into());
    };
    Ok((path, dir))
}

pub(super) fn resolve_dir_with_slots<'a>(
    root_dir: &'a Dir,
    root: &Path,
    parts: &[&str],
    folding: Folding,
    short_names: bool,
) -> io::Result<(PathBuf, Vec<String>, &'a Dir)> {
    let mut path = root.to_path_buf();
    let mut slots = Vec::with_capacity(parts.len());
    let mut current = root_dir;
    for part in parts {
        let Some(index) = find_index(current, part, folding, short_names) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let slot = &current.entries[index];
        let Some(children) = slot.children.as_ref() else {
            return Err(io::ErrorKind::NotADirectory.into());
        };
        path.push(&slot.host);
        slots.push(slot.host.clone());
        current = children;
    }
    Ok((path, slots, current))
}

pub(super) fn resolve_dir_mut<'a>(
    root_dir: &'a mut Dir,
    root: &Path,
    parts: &[&str],
    folding: Folding,
    short_names: bool,
) -> io::Result<(PathBuf, &'a mut Dir)> {
    let mut path = root.to_path_buf();
    let mut current = root_dir;
    for part in parts {
        let Some(index) = find_index(current, part, folding, short_names) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let slot = &mut current.entries[index];
        path.push(&slot.host);
        let Some(children) = slot.children.as_mut() else {
            return Err(io::ErrorKind::NotADirectory.into());
        };
        current = children;
    }
    Ok((path, current))
}

pub(super) fn dir_by_slots_mut<'a>(root_dir: &'a mut Dir, slots: &[String]) -> io::Result<&'a mut Dir> {
    let mut current = root_dir;
    for host in slots {
        let Some(slot) = current.entries.iter_mut().find(|slot| slot.host == *host) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let Some(children) = slot.children.as_mut() else {
            return Err(io::ErrorKind::NotADirectory.into());
        };
        current = children;
    }
    Ok(current)
}

pub(super) fn seed_dir(path: &Path) -> Dir {
    let Ok(read) = fs::read_dir(path) else {
        return Dir::default();
    };
    let mut found: Vec<_> = read.filter_map(Result::ok).collect();
    found.sort_by_key(fs::DirEntry::file_name);
    let mut dir = Dir::default();
    for entry in found {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let host = entry.file_name().to_string_lossy().into_owned();
        let spelling = host.trim_end_matches(['.', ' ']).to_string();
        if spelling.is_empty() {
            continue;
        }
        let children = file_type.is_dir().then(|| seed_dir(&entry.path()));
        dir.entries.push(Slot { spelling, host, short: None, children });
    }
    dir
}

pub(super) fn clear_short_names(dir: &mut Dir) {
    for slot in &mut dir.entries {
        slot.short = None;
        if let Some(children) = &mut slot.children {
            clear_short_names(children);
        }
    }
}

pub(super) fn fill_short_names(dir: &mut Dir, folding: Folding) {
    for index in 0..dir.entries.len() {
        let needs = dir.entries[index].short.is_none() && !short::is_valid_8_3(&dir.entries[index].spelling);
        if needs {
            let spelling = dir.entries[index].spelling.clone();
            let alias = short::generate(&spelling, |candidate| is_taken(dir, Some(index), candidate, folding, true));
            dir.entries[index].short = Some(alias);
        }
        if let Some(children) = &mut dir.entries[index].children {
            fill_short_names(children, folding);
        }
    }
}
