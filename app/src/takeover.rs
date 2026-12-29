//! Takes over the app's folder from a former id.

use std::io;

use server::card::{count, dirs, exists_already, former, metadata};
use server::homebrew::latest::CHECKED_FILE;
use server::homebrew::update::PACKAGE_FILE;
use server::paths;
use server::platform::Fs;
use server::storage::SETTINGS_FILE;

/// What stayed where it was, and why.
#[derive(Debug)]
pub struct Left {
    pub path: String,
    pub cause: io::Error,
}

/// Moves the newest former folder in, before anything reads.
#[inline(never)]
#[optimize(size)]
pub fn take_over(sd: &dyn Fs) -> Vec<Left> {
    let is_folder = |path: &str| sd.stat(path).is_ok_and(|entry| entry.is_folder);
    let Some(id) = former::IDS.into_iter().find(|id| is_folder(&former::folder(id))) else { return Vec::new() };
    let old = former::folder(id);
    // Settings gone from there: a move that began goes on.
    let has_settings = sd.stat(SETTINGS_FILE).is_ok();
    if has_settings && !is_free(sd, &paths::join(&old, paths::name(SETTINGS_FILE))) {
        return Vec::new();
    }
    let mut left = match metadata(sd, dirs::APP) {
        Ok(None) => moved(sd, &old, dirs::APP),
        Ok(Some(_)) => merged(sd, &old),
        Err(cause) => vec![Left { path: old, cause }],
    };
    left.extend(respelled(sd, id));
    // Taken names were told by the start that began.
    left.retain(|left| !has_settings || left.cause.kind() != io::ErrorKind::AlreadyExists);
    left
}

/// Whether surely nothing is at `path`.
fn is_free(sd: &dyn Fs, path: &str) -> bool {
    metadata(sd, path).is_ok_and(|found| found.is_none())
}

/// Renames `from` to `to`; what failed stays.
fn moved(sd: &dyn Fs, from: &str, to: &str) -> Vec<Left> {
    sd.rename(from, to).err().map(|cause| Left { path: from.to_string(), cause }).into_iter().collect()
}

/// Moves each entry of `old` the app's folder lacks.
#[optimize(size)]
fn merged(sd: &dyn Fs, old: &str) -> Vec<Left> {
    let mut names = Vec::new();
    if let Err(cause) = sd.list(old, &mut |entry| {
        names.push(entry.name);
        true
    }) {
        return vec![Left { path: old.to_string(), cause }];
    }
    // Without them, the next start begins from the first.
    names.sort_by_key(|name| paths::is_same(name, paths::name(SETTINGS_FILE)));
    let mut left = Vec::new();
    for name in names {
        let (from, to) = (paths::join(old, &name), paths::join(dirs::APP, &name));
        match metadata(sd, &to) {
            Ok(None) => left.extend(moved(sd, &from, &to)),
            Ok(Some(_)) => left.push(Left { path: from, cause: exists_already() }),
            Err(cause) => left.push(Left { path: from, cause }),
        }
    }
    // Removing is recursive: only a folder seen empty goes.
    if left.is_empty() && count(sd, old, 1).is_ok_and(|found| found == 0) {
        left.extend(sd.remove_dir(old).err().map(|cause| Left { path: old.to_string(), cause }));
    }
    left
}

/// Files once named by the former id, under today's names.
#[optimize(size)]
fn respelled(sd: &dyn Fs, id: &str) -> Vec<Left> {
    let named = [
        (paths::join(dirs::APP, &format!("{id}.checked")), CHECKED_FILE),
        (paths::join(dirs::APP, &format!("update/{id}.cia")), PACKAGE_FILE),
    ];
    named
        .into_iter()
        .filter(|(old, new)| sd.stat(old).is_ok() && is_free(sd, new))
        .flat_map(|(old, new)| moved(sd, &old, new))
        .collect()
}

#[cfg(test)]
mod tests;
