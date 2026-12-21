//! Bringing an entry back; a taken name gets a number.

use std::io;
use std::sync::Arc;

use super::index;
use super::keep::keep_aside;
use super::record::{Book, Entry, Item, Kind, Seen};
use super::shed::{rotate, settle};
use super::{open, publish};
use crate::card;
use crate::failure::{Failure, Fault};
use crate::paths;
use crate::platform::{Fs, RawTicket, Titles};
use crate::state::{Note, State, Transfer};
use crate::titles::ticket_db::TICKET_BYTES_MAX;

/// Where one item came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Where it was.
    pub path: String,
    /// Where it is now: there, or beside with a number.
    pub at: String,
}

/// What a restore brought back, and what it could not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub placed: Vec<Placed>,
    /// Card paths renamed or moved back: `(from, to)`.
    pub moved: Vec<(String, String)>,
    /// Items no longer in the space, by where they were.
    pub missing: Vec<String>,
    /// Items that stay in the space, and why.
    pub failed: Vec<(String, Fault)>,
    /// The entry keeping files whose names replaced items took.
    pub kept: Option<u32>,
}

/// `path` when free, else the first free name beside it.
#[optimize(size)]
fn free_name(fs: &dyn Fs, path: &str, is_folder: bool) -> io::Result<String> {
    if card::metadata(fs, path)?.is_none() {
        return Ok(path.to_string());
    }
    card::free_beside(fs, path, is_folder, 1)
}

/// Keeps the file on a replaced item's name, freeing it.
#[optimize(size)]
fn set_aside(fs: &dyn Fs, state: &State, book: &mut Book, item: &Item, kept: &mut Option<u32>) -> io::Result<()> {
    let Some(found) = card::metadata(fs, &item.path)?.filter(|found| item.kind == Kind::Replaced && !found.is_folder)
    else {
        return Ok(());
    };
    // Not kept, the old lands beside with a number.
    if let Ok(Some(id)) = keep_aside(fs, state, book, &item.path, found.size) {
        *kept = kept.or(Some(id));
    }
    Ok(())
}

/// Installs a kept ticket the console lacks; none when lost.
#[optimize(size)]
fn reinstall(fs: &dyn Fs, titles: Option<&dyn Titles>, stored: &str, item: &Item) -> io::Result<Option<Placed>> {
    let ticket = match card::read_capped(fs, stored, TICKET_BYTES_MAX as u64) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        read => read?,
    };
    let titles = titles.ok_or_else(|| io::Error::from(io::ErrorKind::Unsupported))?;
    let raw = RawTicket::parse(&ticket).ok_or_else(|| Failure::TicketUnreadable.io(io::ErrorKind::InvalidData))?;
    let is_there = || titles.ticket_ids(raw.title).map(|ids| ids.contains(&raw.id));
    if is_there()? {
        // Only the same record lets the copy go.
        if titles.ticket_copy(raw.title, raw.id)?.bytes != ticket {
            return Err(Failure::TicketDiffers.io(io::ErrorKind::AlreadyExists));
        }
    } else {
        titles.install_ticket(&ticket)?;
        // Only a ticket the console lists lets its copy go.
        if !is_there()? {
            return Err(Failure::TicketNotInstalled.io(io::ErrorKind::Other));
        }
    }
    Ok(Some(Placed { path: item.path.clone(), at: item.path.clone() }))
}

/// Brings `item` back; none when the space lost it.
#[optimize(size)]
fn bring_back(fs: &dyn Fs, entry: &Entry, item: &Item, aside: &mut Aside) -> io::Result<Option<Placed>> {
    if item.kind == Kind::Ticket {
        return reinstall(fs, aside.titles, &entry.stored(item), item);
    }
    let from = match (item.kind, &item.to) {
        (Kind::Moved, Some(to)) => to.clone(),
        _ => entry.stored(item),
    };
    let Some(found) = card::metadata(fs, &from)? else { return Ok(None) };
    // A moved file changed since is another file now.
    let is_changed = |seen: Seen| found.size != seen.size || seen.mtime.is_some_and(|time| found.mtime != Some(time));
    if item.seen.is_some_and(is_changed) {
        return Ok(None);
    }
    // Only its case changed: the name is its own.
    if paths::is_same(&from, &item.path) {
        card::respell(fs, &from, &item.path, |spare| aside.state.log(Note::respell_via(&from, spare)))?;
        return Ok(Some(Placed { path: item.path.clone(), at: item.path.clone() }));
    }
    card::ensure_dirs(fs, paths::parent(&item.path))?;
    set_aside(fs, aside.state, aside.book, item, &mut aside.kept)?;
    let at = free_name(fs, &item.path, item.is_folder)?;
    fs.rename(&from, &at)?;
    Ok(Some(Placed { path: item.path.clone(), at }))
}

/// What a restore uses to keep named files, and tickets.
struct Aside<'a> {
    state: &'a State,
    book: &'a mut Book,
    kept: Option<u32>,
    /// Installs kept tickets; without it they stay in the space.
    titles: Option<&'a dyn Titles>,
}

/// Which entry a restore brings back.
#[derive(Clone, Copy)]
pub(super) enum Pick<'a> {
    Id(u32),
    /// The newest that changed something in this folder.
    NewestIn(&'a str),
}

/// Brings entry `id` back, last change first; tickets stay kept.
#[optimize(size)]
pub fn restore(fs: &dyn Fs, state: &State, id: u32) -> io::Result<Restored> {
    restore_with(fs, state, None, Pick::Id(id), &mut |_| None)
}

/// Like `restore`; `found` hears of the entry before anything moves.
#[inline(never)]
#[optimize(size)]
pub(super) fn restore_with(
    fs: &dyn Fs,
    state: &State,
    titles: Option<&dyn Titles>,
    pick: Pick,
    found: &mut dyn FnMut(&Entry) -> Option<Arc<Transfer>>,
) -> io::Result<Restored> {
    let (_held, mut book) = open(fs, state)?;
    let at = match pick {
        Pick::Id(id) => book.entries.iter().position(|entry| entry.id == id),
        Pick::NewestIn(folder) => book.entries.iter().rposition(|entry| entry.touches(folder)),
    };
    let Some(at) = at else { return Err(Failure::UndoGone.io(io::ErrorKind::NotFound)) };
    let entry = book.entries.remove(at);
    let transfer = found(&entry);
    let mut restored = Restored::default();
    let mut left = Vec::new();
    let mut aside = Aside { state, book: &mut book, kept: None, titles };
    for item in entry.items.iter().rev() {
        match bring_back(fs, &entry, item, &mut aside) {
            Ok(Some(placed)) => {
                if item.kind == Kind::Moved
                    && let Some(from) = &item.to
                {
                    if let Some(transfer) = &transfer {
                        transfer.record_move(from.as_str(), placed.at.as_str());
                    }
                    restored.moved.push((from.clone(), placed.at.clone()));
                }
                restored.placed.push(placed);
            }
            Ok(None) => restored.missing.push(item.path.clone()),
            Err(error) => {
                restored.failed.push((item.path.clone(), Fault::of_io(&error)));
                left.push(item.clone());
            }
        }
    }
    restored.kept = aside.kept;
    if left.is_empty() {
        settle(fs, state, &book, std::slice::from_ref(&entry), None)?;
    } else {
        left.reverse();
        book.entries.insert(at, Entry { id: entry.id, when: entry.when, items: left });
        index::write(fs, &book)?;
        publish(state, &book);
    }
    // What was set aside may push the oldest out.
    if restored.kept.is_some() {
        rotate(fs, state, &mut book, super::limit_now(state))?;
    }
    log(state, &entry, &restored);
    Ok(restored)
}

/// The log lines of one restore.
#[optimize(size)]
fn log(state: &State, entry: &Entry, restored: &Restored) {
    for placed in restored.placed.iter().filter(|placed| placed.at != placed.path) {
        state.log(Note::undo_beside(&placed.path, paths::name(&placed.at)));
    }
    for path in &restored.missing {
        state.log(Note::undo_item_failed(paths::name(path), Failure::UndoGone));
    }
    for (path, fault) in &restored.failed {
        state.log(Note::undo_item_failed(paths::name(path), fault.clone()));
    }
    if !restored.placed.is_empty() {
        state.log(Note::undo_restored(entry.subject()));
    }
}
