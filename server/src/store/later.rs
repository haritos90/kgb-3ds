//! Play later, a filter of the games, and adding.

#[cfg(test)]
mod tests;

use std::io;

use lang::search::{Terms, name_key, plain};

use super::games::{KINDS, View};
use super::shelf::Shelf;
use super::{Sort, SortKey};
use crate::failure::{Failure, Fault, Result};
use crate::games::play_later::{self, Marked, Refusal};
use crate::games::{self, Found, TitleIds};
use crate::platform::Fs;

/// The table's index, when it reads.
fn catalogue(shelf: &Shelf, fs: &dyn Fs) -> Option<games::Catalogue> {
    match shelf.games(fs) {
        Ok(Found::Ready(catalogue)) => Some(catalogue),
        Ok(Found::NoTable | Found::Unindexed) | Err(_) => None,
    }
}

fn publisher(row: &Marked) -> &str {
    row.game.as_ref().map_or("", |game| &game.publisher)
}

/// Leaves the rows `view` keeps, in its order.
#[optimize(size)]
pub(super) fn narrow(view: &View, marked: &mut Vec<Marked>) {
    let terms = Terms::of(&view.text);
    marked.retain(|row| {
        let game = row.game.as_ref();
        view.kind.is_none_or(|chosen| game.is_some_and(|game| chosen.has(game)))
            && view.genre.is_none_or(|genre| game.is_some_and(|game| game.store.genres().any(|own| own == genre)))
            && terms.matches(&[row.name(), publisher(row)])
    });
    order(marked, view.sort);
}

fn folded(text: &str) -> String {
    plain(text).collect()
}

/// Sorts `marked`; rows without the value come last, either way.
#[optimize(size)]
fn order(marked: &mut [Marked], sort: Sort) {
    if sort.key == SortKey::Added {
        // The list's own order; the console's clock may turn back.
        if !sort.is_descending {
            marked.reverse();
        }
        return;
    }
    // The text sorted by, and the day; none lacks both.
    let value = |row: &Marked| match sort.key {
        SortKey::Publisher => Some((folded(publisher(row)), 0)).filter(|(text, _)| !text.is_empty()),
        SortKey::Released => row.game.as_ref().and_then(|game| game.released).map(|day| (String::new(), day)),
        _ => (!row.name().is_empty()).then(|| (String::new(), 0)),
    };
    marked.sort_by_cached_key(|row| {
        let value = value(row);
        (value.is_none(), value, row.name().is_empty(), name_key(row.name()))
    });
    if sort.is_descending {
        let split = marked.partition_point(|row| value(row).is_some());
        marked[..split].reverse();
    }
}

impl From<Refusal> for Fault {
    fn from(refusal: Refusal) -> Fault {
        match refusal {
            Refusal::Installed => Failure::PlayLaterInstalled.into(),
            Refusal::Full => Failure::PlayLaterFull.into(),
            Refusal::Card(error) => error.into(),
        }
    }
}

/// When title `id` was listed; none when it is not.
fn listed_since(fs: &dyn Fs, id: u64) -> io::Result<Option<u64>> {
    Ok(play_later::entries(fs)?.iter().find(|entry| entry.id == id).map(|entry| entry.added))
}

/// Lists the table's title `id`; answers when it was added.
#[optimize(size)]
pub fn add(shelf: &Shelf, fs: &dyn Fs, id: u64, now: u64, installed: &TitleIds) -> Result<u64> {
    if installed.contains(id) {
        return Err(Refusal::Installed.into());
    }
    if let Some(added) = listed_since(fs, id)? {
        return Ok(added);
    }
    let games = games::lookup(fs, catalogue(shelf, fs).as_ref(), &TitleIds::new([id]))?.unwrap_or_default();
    let game = games.into_iter().find(|game| KINDS.contains(&game.kind)).ok_or(Failure::NotInGamesTable)?;
    if play_later::add(fs, id, &game.name, now, installed)? {
        return Ok(now);
    }
    // Another request added it first.
    Ok(listed_since(fs, id)?.unwrap_or(now))
}
