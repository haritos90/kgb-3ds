//! The Play later section: listed titles, joined with the table.

#[cfg(test)]
mod tests;

use std::io;

use lang::search::{Terms, plain};

use super::games::KINDS;
use super::shelf::Shelf;
use super::{Counts, Filter, Section, Sort, SortKey};
use crate::catalog::{Genre, Listed};
use crate::failure::{Failure, Fault, Result};
use crate::games::play_later::{self, Listing, Marked, Refusal};
use crate::games::{self, Found, Presence, TitleIds};
use crate::platform::Fs;

/// What a person chose to see of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub filter: Filter,
    /// None keeps every kind, unknown ones too.
    pub kind: Option<Listed>,
    pub genre: Option<Genre>,
    pub sort: Sort,
    pub text: String,
}

impl Default for View {
    fn default() -> View {
        View {
            filter: Filter::All,
            kind: None,
            genre: None,
            sort: Sort::first(Section::PlayLater),
            text: String::new(),
        }
    }
}

/// What a view keeps, in its order, and its counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Narrowed {
    pub shown: Vec<u16>,
    pub counts: Counts,
}

/// The whole list; it needs no table.
pub fn read(shelf: &Shelf, fs: &dyn Fs, installed: &TitleIds) -> io::Result<Listing> {
    let catalogue = catalogue(shelf, fs);
    play_later::listing(fs, catalogue.as_ref(), installed)
}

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

/// The rows of a listing that `view` keeps.
pub fn narrow(view: &View, marked: &[Marked]) -> Narrowed {
    let terms = Terms::of(&view.text);
    let keeps = |row: &Marked| {
        let game = row.game.as_ref();
        view.kind.is_none_or(|kind| game.is_some_and(|game| game.kind == kind))
            && view.genre.is_none_or(|genre| game.is_some_and(|game| game.store.genres().any(|own| own == genre)))
            && terms.matches(&[row.name(), publisher(row)])
    };
    let mut shown: Vec<u16> = (0..).zip(marked).filter(|(_, row)| keeps(row)).map(|(at, _)| at).collect();
    let is_installed = |at: &u16| marked[usize::from(*at)].is_installed;
    let (any, installed) = (shown.len(), shown.iter().filter(|at| is_installed(at)).count());
    let counts = games::Counts { any, installed, not_installed: any - installed };
    match view.filter.presence() {
        Presence::Any => {}
        Presence::Installed => shown.retain(is_installed),
        Presence::NotInstalled => shown.retain(|at| !is_installed(at)),
    }
    order(&mut shown, marked, view.sort);
    Narrowed { shown, counts: Counts::by(|filter| counts.of(filter.presence())) }
}

fn folded(text: &str) -> String {
    plain(text).collect()
}

/// Sorts `shown`; rows without the value come last, either way.
fn order(shown: &mut [u16], marked: &[Marked], sort: Sort) {
    if sort.key == SortKey::Added {
        // The list's own order; the console's clock may turn back.
        if !sort.is_descending {
            shown.reverse();
        }
        return;
    }
    // The text sorted by, and the day; none lacks both.
    let value = |row: &Marked| match sort.key {
        SortKey::Publisher => Some((folded(publisher(row)), 0)).filter(|(text, _)| !text.is_empty()),
        SortKey::Released => row.game.as_ref().and_then(|game| game.released).map(|day| (String::new(), day)),
        _ => (!row.name().is_empty()).then(|| (String::new(), 0)),
    };
    shown.sort_by_cached_key(|at| {
        let row = &marked[usize::from(*at)];
        let value = value(row);
        (value.is_none(), value, row.name().is_empty(), folded(row.name()), *at)
    });
    if sort.is_descending {
        let split = shown.partition_point(|at| value(&marked[usize::from(*at)]).is_some());
        shown[..split].reverse();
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
