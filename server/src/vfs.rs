//! The storages as clients see them.

use crate::config::Order;
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::http::Reply;
use crate::json::Object;
use crate::paths;
use crate::platform::Entry;
use crate::storage::protected::{holds_identifying, is_identifying};
use crate::storage::{SHARED_FOLDERS, holds_kept, in_folder, in_nand, is_kept, secret_within};
use crate::titles::forwarder;

/// The most levels a walk goes below its start.
pub(crate) const MAX_WALK_DEPTH: usize = 32;

/// What a walk meets at a path.
pub(crate) enum Step<'a> {
    Entry(&'a Entry),
    /// A folder whose listing failed.
    Unread(&'a Fault),
}

pub(crate) fn entry_at(runtime: &Runtime, path: &str) -> Result<Entry> {
    Ok(runtime.fs.stat(path)?)
}

/// Whether the network never sends the file at `path`.
pub(crate) fn is_unreadable(path: &str) -> bool {
    in_folder(path).is_some_and(|found| is_identifying(&found.storage_path()))
}

/// Refuses inside a storage folder, which is unknown while closed.
fn refuse_in_folder(runtime: &Runtime, path: &str, is_copy: bool) -> Result<()> {
    // Copies out of the game card and saves stay open.
    let found = if is_copy { in_nand(path) } else { in_folder(path) };
    let Some(found) = found else { return Ok(()) };
    runtime.fs.stat(found.folder.path)?;
    let is_identifying = is_copy && holds_identifying(&found.storage_path());
    Err(Fault::from(if is_identifying { Failure::UniqueToConsole } else { found.folder.refusal() }))
}

/// Refuses changing `path` in NAND, the game card, app files.
pub(crate) fn refuse_change(runtime: &Runtime, path: &str) -> Result<()> {
    refuse_in_folder(runtime, path, false)?;
    if holds_kept(path) { Err(Failure::KeptReadOnly.into()) } else { Ok(()) }
}

/// Refuses copying NAND, an app file or secrets' folders.
pub(crate) fn refuse_copy(runtime: &Runtime, path: &str) -> Result<()> {
    refuse_in_folder(runtime, path, true)?;
    let why = if is_kept(path) { Some(Failure::KeptReadOnly) } else { secret_within(path) };
    why.map_or(Ok(()), |why| Err(why.into()))
}

/// The storage folders open now.
fn folder_entries(runtime: &Runtime) -> impl Iterator<Item = Entry> + '_ {
    SHARED_FOLDERS.iter().filter_map(|folder| runtime.fs.stat(folder.path).ok())
}

pub(crate) fn each_entry(runtime: &Runtime, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> Result<()> {
    if path == "/" {
        for entry in folder_entries(runtime) {
            if !each(entry) {
                return Ok(());
            }
        }
    }
    each_stored(runtime, path, each)
}

/// Whether the root's `name` is a folder the server makes.
fn is_reserved(name: &str) -> bool {
    SHARED_FOLDERS.iter().any(|folder| folder.name() == name)
}

/// A storage's entries, the root's reserved names hidden.
fn each_stored(runtime: &Runtime, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> Result<()> {
    runtime.fs.list(path, &mut |entry| if path == "/" && is_reserved(&entry.name) { true } else { each(entry) })?;
    Ok(())
}

/// A folder's entries as JSON, reserved folders first.
pub(crate) fn listing(runtime: &Runtime, path: &str, entry: &Entry) -> Result<Reply<'static>> {
    if !entry.is_folder {
        return Err(Failure::NotAFolder.into());
    }
    let mut entries = Vec::new();
    each_stored(runtime, path, &mut |entry| {
        entries.push(entry);
        true
    })?;
    Order::default().apply(&mut entries);
    let mut rows = Vec::new();
    if path == "/" {
        for folder in folder_entries(runtime) {
            rows.push(Row::Folder(folder));
        }
    }
    for entry in entries {
        rows.push(Row::Entry(entry));
    }
    let head = Object::new().string("path", path).bool("read_only", in_folder(path).is_some());
    let (folder, games) = (path.to_string(), forwarder_games(runtime));
    Ok(Reply::rows(head.array_field("entries"), rows, move |row, obj| row.object(obj, &folder, &games)))
}

/// The games forwarder titles start, as listed now.
fn forwarder_games(runtime: &Runtime) -> Vec<String> {
    let mut games = Vec::new();
    runtime.system.listed(&mut |titles| games = forwarder_paths(titles));
    games
}

fn forwarder_paths(titles: &[crate::platform::Title]) -> Vec<String> {
    titles.iter().filter_map(|title| title.starts.as_ref()?.card_path().map(str::to_string)).collect()
}

/// One line of a listing.
enum Row {
    /// A storage folder.
    Folder(Entry),
    Entry(Entry),
}

impl Row {
    /// Entries holding forwarders' `games` count their icons.
    fn object(self, obj: Object, folder: &str, games: &[String]) -> Object {
        match self {
            Row::Folder(entry) => obj.string("name", &entry.name).bool("dir", true).bool("read_only", true),
            Row::Entry(entry) => {
                let path = paths::join(folder, &entry.name);
                let icons = games.iter().filter(|game| forwarder::holds(&path, game)).count() as u64;
                let obj = obj
                    .string("name", &entry.name)
                    .bool("dir", entry.is_folder)
                    .number("size", entry.size)
                    .optional_number("mtime", entry.mtime);
                let obj = if !entry.is_folder && is_unreadable(&path) { obj.bool("unreadable", true) } else { obj };
                if icons > 0 { obj.number("icons", icons) } else { obj }
            }
        }
    }
}

/// Calls `each` for `path` and `depth` levels below it.
pub(crate) fn walk(
    runtime: &Runtime,
    path: &str,
    entry: &Entry,
    depth: usize,
    each: &mut dyn FnMut(&str, Step<'_>) -> Result<()>,
) -> Result<()> {
    each(path, Step::Entry(entry))?;
    if entry.is_folder && depth > 0 { walk_below(runtime, path, depth, each) } else { Ok(()) }
}

/// A folder's entries, then its subfolders' when `depth` allows.
fn walk_below(
    runtime: &Runtime,
    path: &str,
    depth: usize,
    each: &mut dyn FnMut(&str, Step<'_>) -> Result<()>,
) -> Result<()> {
    // Subfolders wait until this listing closes.
    let mut folders = Vec::new();
    let mut result = Ok(());
    let listed = each_entry(runtime, path, &mut |entry| {
        let at = paths::join(path, &entry.name);
        result = each(&at, Step::Entry(&entry));
        // A walk enters a storage folder only from inside it.
        let is_door = in_folder(&at).is_some() && in_folder(path).is_none();
        if entry.is_folder && depth > 1 && !is_door {
            folders.push(at);
        }
        result.is_ok()
    });
    result?;
    if let Err(fault) = listed {
        return each(path, Step::Unread(&fault));
    }
    folders.iter().try_for_each(|folder| walk_below(runtime, folder, depth - 1, each))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::platform::{Media, Runner, Starts, Title};

    #[test]
    fn forwarder_games_skips_bundled_runners_without_a_card_path() {
        let card = Title {
            id: 0x0004_0000_0FF4_0100,
            media: Some(Media::Sd),
            starts: Some(Arc::new(Starts { path: "/roms/gb/Game.gb".into(), ..Starts::default() })),
            ..Title::default()
        };
        let bundled = Title {
            id: 0x0004_0000_0931_0200,
            media: Some(Media::Sd),
            starts: Some(Arc::new(Starts { runner: Runner::RedViper, ..Starts::default() })),
            ..Title::default()
        };
        assert_eq!(forwarder_paths(&[card, bundled]), vec!["/roms/gb/Game.gb".to_string()]);
    }
}
