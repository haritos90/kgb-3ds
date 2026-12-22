//! The Games section: views of the games table.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;
use std::time::Instant;

use lang::search::tidied;

use super::shelf::Shelf;
use super::{Counts, Filter, Section, Sort, SortKey};
use crate::catalog::{Genre, Listed};
use crate::games::{self, Catalogue, Found, Matches, Query, Reading, RowMarks, Shown, TitleIds};
use crate::platform::Fs;

/// The kinds the Store lists; add-ons belong to their game.
pub const KINDS: [Listed; 4] = [Listed::Game, Listed::DsiWare, Listed::VirtualConsole, Listed::Demo];

/// What a person chose to see of the games.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub filter: Filter,
    /// One of `KINDS`; none keeps them all.
    pub kind: Option<Listed>,
    pub genre: Option<Genre>,
    /// One copy of a game sold in several regions.
    pub is_one_per_game: bool,
    pub sort: Sort,
    pub text: String,
}

impl Default for View {
    fn default() -> View {
        View {
            filter: Filter::All,
            kind: None,
            genre: None,
            is_one_per_game: true,
            sort: Sort::first(Section::Games),
            text: String::new(),
        }
    }
}

impl From<SortKey> for games::SortKey {
    /// Orders the table lacks read as by name.
    fn from(key: SortKey) -> games::SortKey {
        match key {
            SortKey::Publisher => games::SortKey::Publisher,
            SortKey::Released => games::SortKey::Released,
            SortKey::Name | SortKey::Stars | SortKey::Newest | SortKey::Added => games::SortKey::Name,
        }
    }
}

impl View {
    /// What the table is asked on a console of `region`.
    pub fn query(&self, region: Option<&'static str>) -> Query {
        Query {
            kinds: self.kind.map_or_else(|| KINDS.to_vec(), |kind| vec![kind]),
            platforms: Vec::new(),
            genre: self.genre,
            regions: Vec::new(),
            is_one_per_game: self.is_one_per_game,
            region_first: region.filter(|_| self.is_one_per_game),
            presence: self.filter.presence(),
            text: tidied(&self.text),
            sort: games::Sort { key: self.sort.key.into(), is_descending: self.sort.is_descending },
        }
    }
}

/// The rows a view keeps, in its order.
#[derive(Clone, Debug)]
pub struct Rows {
    matches: Arc<Matches>,
    marks: Arc<RowMarks>,
    total: usize,
}

impl Rows {
    pub fn len(&self) -> usize {
        self.matches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    /// Every row of the table, whatever the view.
    pub fn total(&self) -> usize {
        self.total
    }

    pub fn counts(&self) -> Counts {
        let counts = self.matches.counts();
        Counts::by(|filter| counts.of(filter.presence()))
    }

    /// The bytes it holds besides its own size.
    pub fn bytes(&self) -> usize {
        self.matches.bytes() + self.marks.bytes()
    }

    /// Up to `count` games from place `first`; none past it.
    pub fn window(&self, fs: &dyn Fs, first: usize, count: usize) -> io::Result<Vec<Shown>> {
        self.matches.window(fs, &self.marks, first, count)
    }

    /// The same, read one by one as they are taken.
    pub fn read(&self, fs: &dyn Fs, first: usize, count: usize) -> io::Result<Reading> {
        self.matches.read(fs, &self.marks, first, count)
    }
}

/// The rows `view` keeps; none without an indexed table.
pub fn browse(shelf: &Shelf, fs: &dyn Fs, view: &View, installed: &TitleIds) -> io::Result<Option<Rows>> {
    rows(shelf, fs, view, installed, |catalogue, query, marks| Ok(Arc::new(catalogue.query(fs, &query, marks)?)))
}

/// Like `browse`, keeping a page's last answer on the shelf.
pub fn browse_kept(
    shelf: &Shelf,
    fs: &dyn Fs,
    view: &View,
    installed: &TitleIds,
    now: Instant,
) -> io::Result<Option<Rows>> {
    rows(shelf, fs, view, installed, |catalogue, query, marks| shelf.matches(fs, catalogue, query, marks, now))
}

fn rows(
    shelf: &Shelf,
    fs: &dyn Fs,
    view: &View,
    installed: &TitleIds,
    find: impl FnOnce(&Catalogue, Query, &Arc<RowMarks>) -> io::Result<Arc<Matches>>,
) -> io::Result<Option<Rows>> {
    let Found::Ready(catalogue) = shelf.games(fs)? else { return Ok(None) };
    let marks = shelf.marks(fs, &catalogue, installed)?;
    let matches = find(&catalogue, view.query(shelf.share().region), &marks)?;
    Ok(Some(Rows { matches, marks, total: catalogue.rows() }))
}
