//! The Games section: views of the games table.

#[cfg(test)]
mod tests;

use std::io;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use lang::search::tidied;

use super::shelf::Shelf;
use super::{Counts, Filter, Section, Sort, SortKey, later};
use crate::catalog::{Genre, Listed};
use crate::games::play_later::{self, Marked};
use crate::games::{self, Catalogue, Found, Game, GameType, Matches, Query, RowMarks, Shown, TitleIds};
use crate::platform::Fs;

/// The kinds the Store lists; add-ons belong to their game.
pub const KINDS: [Listed; 4] = [Listed::Game, Listed::DsiWare, Listed::VirtualConsole, Listed::Demo];

/// Whether a game starts as one row for all regions.
pub const IS_ONE_PER_GAME: bool = true;

/// What a person chose to see of the games.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub filter: Filter,
    /// None keeps all of `KINDS`.
    pub kind: Option<GameType>,
    pub genre: Option<Genre>,
    /// One copy of each game; not under Play later.
    pub is_one_per_game: bool,
    /// One of `REGIONS_FIRST`; none for the console's own.
    pub region_first: Option<&'static str>,
    pub sort: Sort,
    pub text: String,
}

impl Default for View {
    fn default() -> View {
        View {
            filter: Filter::All,
            kind: None,
            genre: None,
            is_one_per_game: IS_ONE_PER_GAME,
            region_first: None,
            sort: Sort::first(Section::Games, Filter::All),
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
    /// The same choices under `filter`, in an order it offers.
    pub fn under(self, filter: Filter) -> View {
        let orders = SortKey::of(Section::Games, filter);
        let is_kept = orders == SortKey::of(Section::Games, self.filter);
        View { filter, sort: if is_kept { self.sort } else { Sort::by(orders[0]) }, ..self }
    }

    /// What a console of region `own` asks the table.
    fn query(&self, own: Option<&'static str>) -> Query {
        let sort = games::Sort { key: self.sort.key.into(), is_descending: self.sort.is_descending };
        Query {
            kinds: self.kind.map_or_else(|| KINDS.to_vec(), |chosen| vec![chosen.kind()]),
            platforms: self.kind.and_then(GameType::platform).into_iter().collect(),
            needs_new_3ds: self.kind.and_then(GameType::needs_new_3ds),
            genre: self.genre,
            regions: Vec::new(),
            is_one_per_game: self.is_one_per_game,
            region_first: self.region_first.or(own).filter(|_| self.is_one_per_game),
            presence: self.filter.presence(),
            text: tidied(&self.text),
            // Play later asks for the counts alone.
            sort: if self.filter == Filter::PlayLater { games::Sort::default() } else { sort },
        }
    }
}

/// A window's row, from the table or Play later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Table(Shown),
    Listed(Marked),
}

impl Row {
    pub fn id(&self) -> u64 {
        match self {
            Row::Table(shown) => shown.game.id,
            Row::Listed(marked) => marked.entry.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Row::Table(shown) => &shown.game.name,
            Row::Listed(marked) => marked.name(),
        }
    }

    /// None for a listed title the table lacks.
    pub fn game(&self) -> Option<&Game> {
        match self {
            Row::Table(shown) => Some(&shown.game),
            Row::Listed(marked) => marked.game.as_ref(),
        }
    }

    pub fn is_installed(&self) -> bool {
        match self {
            Row::Table(shown) => shown.is_installed,
            Row::Listed(marked) => marked.is_installed,
        }
    }

    /// It is on Play later.
    pub fn is_listed(&self) -> bool {
        match self {
            Row::Table(shown) => shown.is_listed,
            Row::Listed(_) => true,
        }
    }

    /// When it was listed; told under Play later only.
    pub fn added(&self) -> Option<u64> {
        match self {
            Row::Table(_) => None,
            Row::Listed(marked) => Some(marked.entry.added),
        }
    }
}

/// Where a view's rows come from.
#[derive(Clone, Debug)]
enum Source {
    Table {
        matches: Arc<Matches>,
        marks: Arc<RowMarks>,
    },
    /// Listed titles as shown; none without a table to browse.
    List(Arc<Vec<Marked>>),
}

/// The rows a view keeps, in its order.
#[derive(Clone, Debug)]
pub struct Rows {
    source: Source,
    counts: Counts,
    /// The table's rows; none without a table to browse.
    table: Option<usize>,
}

impl Rows {
    pub fn len(&self) -> usize {
        match &self.source {
            Source::Table { matches, .. } => matches.len(),
            Source::List(marked) => marked.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What the table answered; none for Play later.
    fn matches(&self) -> Option<&Matches> {
        match &self.source {
            Source::Table { matches, .. } => Some(matches),
            Source::List(_) => None,
        }
    }

    /// Whether the card holds an indexed table.
    pub fn has_table(&self) -> bool {
        self.table.is_some()
    }

    /// Every row of the table, whatever the view.
    pub fn total(&self) -> usize {
        self.table.unwrap_or_default()
    }

    /// The bytes the rows' places and marks hold.
    pub fn bytes(&self) -> usize {
        match &self.source {
            Source::Table { matches, marks } => matches.bytes() + marks.bytes(),
            Source::List(marked) => marked.capacity() * size_of::<Marked>(),
        }
    }

    /// Each filter's rows; Play later always counts its whole list.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Where game `id` stands in these rows, if kept.
    pub fn place_of(&self, shelf: &Shelf, fs: &dyn Fs, id: u64) -> io::Result<Option<usize>> {
        match &self.source {
            Source::Table { matches, .. } => matches.place_of(fs, shelf.loaded(&matches.catalogue()).as_ref(), id),
            Source::List(marked) => Ok(marked.iter().position(|row| row.entry.id == id)),
        }
    }

    /// Up to `count` rows from place `first`; none past it.
    pub fn window(&self, fs: &dyn Fs, first: usize, count: usize) -> io::Result<Vec<Row>> {
        self.read(fs, first, count)?.collect()
    }

    /// Up to `count` rows, taking places from `shelf` when held.
    pub fn window_on(&self, shelf: &Shelf, fs: &dyn Fs, first: usize, count: usize) -> io::Result<Vec<Row>> {
        self.read_on(shelf, fs, first, count)?.collect()
    }

    /// The same, read one by one as they are taken.
    pub fn read(&self, fs: &dyn Fs, first: usize, count: usize) -> io::Result<Reading> {
        self.read_from(None, fs, first, count)
    }

    /// As `read`, taking places from `shelf` when held.
    pub fn read_on(&self, shelf: &Shelf, fs: &dyn Fs, first: usize, count: usize) -> io::Result<Reading> {
        self.read_from(Some(shelf), fs, first, count)
    }

    fn read_from(&self, shelf: Option<&Shelf>, fs: &dyn Fs, first: usize, count: usize) -> io::Result<Reading> {
        Ok(match &self.source {
            Source::Table { matches, marks } => {
                let loaded = shelf.and_then(|shelf| shelf.loaded(&matches.catalogue()));
                Reading::Table(matches.read_with(fs, loaded.as_ref(), marks, first, count)?)
            }
            Source::List(marked) => {
                let end = first.saturating_add(count).min(marked.len());
                Reading::List { marked: marked.clone(), places: first..end }
            }
        })
    }
}

/// A window's rows, each made when it is taken.
pub enum Reading {
    Table(games::Reading),
    List { marked: Arc<Vec<Marked>>, places: Range<usize> },
}

impl Iterator for Reading {
    type Item = io::Result<Row>;

    fn next(&mut self) -> Option<io::Result<Row>> {
        match self {
            Reading::Table(reading) => Some(reading.next()?.map(Row::Table)),
            Reading::List { marked, places } => Some(Ok(Row::Listed(marked.get(places.next()?)?.clone()))),
        }
    }
}

/// The rows `view` keeps, with every filter's count.
pub fn browse(shelf: &Shelf, fs: &dyn Fs, view: &View, installed: &TitleIds) -> io::Result<Rows> {
    browse_from(shelf, fs, view, installed, None)
}

/// The same, sought among `older` rows where that will do.
pub fn browse_from(
    shelf: &Shelf,
    fs: &dyn Fs,
    view: &View,
    installed: &TitleIds,
    older: Option<&Rows>,
) -> io::Result<Rows> {
    let older = older.and_then(Rows::matches);
    let find = |catalogue: &Catalogue, query: Query, marks: &Arc<RowMarks>| {
        let matches = match shelf.loaded(catalogue) {
            Some(loaded) => loaded.query_from(&query, marks, older)?,
            None => catalogue.query_from(fs, &query, marks, older)?,
        };
        Ok(Arc::new(matches))
    };
    rows(shelf, fs, view, installed, find)
}

/// Like `browse`, keeping a page's last answer on the shelf.
pub fn browse_kept(shelf: &Shelf, fs: &dyn Fs, view: &View, installed: &TitleIds, now: Instant) -> io::Result<Rows> {
    rows(shelf, fs, view, installed, |catalogue, query, marks| shelf.matches(fs, catalogue, query, marks, now))
}

/// The table's answer to a view.
struct Answer {
    catalogue: Catalogue,
    marks: Arc<RowMarks>,
    matches: Arc<Matches>,
}

/// Asks the table by `find`; none without an indexed one.
fn answer(
    shelf: &Shelf,
    fs: &dyn Fs,
    view: &View,
    installed: &TitleIds,
    find: impl FnOnce(&Catalogue, Query, &Arc<RowMarks>) -> io::Result<Arc<Matches>>,
) -> io::Result<Option<Answer>> {
    let Found::Ready(catalogue) = shelf.games(fs)? else { return Ok(None) };
    let marks = shelf.marks(fs, &catalogue, installed)?;
    let matches = find(&catalogue, view.query(shelf.share().region), &marks)?;
    Ok(Some(Answer { catalogue, marks, matches }))
}

fn rows(
    shelf: &Shelf,
    fs: &dyn Fs,
    view: &View,
    installed: &TitleIds,
    find: impl FnOnce(&Catalogue, Query, &Arc<RowMarks>) -> io::Result<Arc<Matches>>,
) -> io::Result<Rows> {
    let is_list = view.filter == Filter::PlayLater;
    let answer = match answer(shelf, fs, view, installed, find) {
        // The list shows whatever is wrong with the table.
        Err(error) if is_list && error.kind() != io::ErrorKind::Interrupted => None,
        found => found?,
    };
    let table = answer.as_ref().map(|answer| answer.catalogue.rows());
    let kept = answer.as_ref().map_or_default(|answer| answer.matches.counts());
    let counts =
        |listed| Counts::by(|filter| if filter == Filter::PlayLater { listed } else { kept.of(filter.presence()) });
    if is_list {
        let catalogue = answer.map(|answer| answer.catalogue);
        let mut marked = play_later::listing(fs, catalogue.as_ref(), installed)?.marked;
        let counts = counts(marked.len());
        later::narrow(view, &mut marked);
        return Ok(Rows { source: Source::List(Arc::new(marked)), counts, table });
    }
    // The games show without a list that cannot be read.
    let listed = match shelf.listed(fs) {
        Ok(listed) => listed.len(),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
        Err(_) => 0,
    };
    let counts = counts(listed);
    let source = answer
        .map_or_else(|| Source::List(Arc::default()), |Answer { marks, matches, .. }| Source::Table { matches, marks });
    Ok(Rows { source, counts, table })
}
