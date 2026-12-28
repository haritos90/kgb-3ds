//! Queries over the index, and windows of what they keep.

use std::sync::Arc;
use std::{io, vec};

use lang::search::{FOLD_GROWTH, SEARCH_CHARS, Terms};

use super::index::{
    Catalogue, EDITION_BYTES, Edition, FACTS_AT, FACTS_BYTES, Head, Loaded, PLACE_BYTES, Place, RANK_BYTES, Source,
    changed, section,
};
use super::lookup::Lines;
use super::marks::{RowMarks, RowSet};
use super::row::{Filter, REGION_FREE, region_number};
use super::scan::{Piece, lines};
use super::{CHUNK_BYTES, Game, Presence, Query, REGIONS_FIRST, Sort};
use crate::bytes::{u16_le, u32_le};
use crate::failure::Failure;
use crate::platform::{FileRead, Fs};

/// The most bytes the searched words take, folded.
const TERMS_MAX_BYTES: usize = FOLD_GROWTH * SEARCH_CHARS * char::MAX_LEN_UTF8;

/// The most bytes a query works in besides its answer.
pub const fn query_scratch_bytes(rows: usize) -> usize {
    CHUNK_BYTES + RowSet::bytes_for(rows) + TERMS_MAX_BYTES
}

/// What one query works in, each part sized when made.
pub(super) struct Scratch {
    chunk: Vec<u8>,
    /// The rows still kept.
    kept: RowSet,
    terms: Terms,
}

impl Scratch {
    pub(super) fn new(rows: usize, text: &str) -> Scratch {
        Scratch { chunk: vec![0; CHUNK_BYTES], kept: RowSet::new(rows), terms: Terms::of(text) }
    }

    /// The bytes it holds.
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.chunk.capacity() + self.kept.bytes() + self.terms.bytes()
    }
}

/// The rows each `Presence` keeps under a query's other filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub any: usize,
    pub installed: usize,
    pub not_installed: usize,
}

impl Counts {
    pub fn of(self, presence: Presence) -> usize {
        match presence {
            Presence::Any => self.any,
            Presence::Installed => self.installed,
            Presence::NotInstalled => self.not_installed,
        }
    }
}

impl Catalogue {
    /// The rows `query` keeps, in its order.
    pub fn query(&self, fs: &dyn Fs, query: &Query, marks: &RowMarks) -> io::Result<Matches> {
        self.query_from(fs, query, marks, None)
    }

    /// The same, sought among `older` rows where that will do.
    pub fn query_from(
        &self,
        fs: &dyn Fs,
        query: &Query,
        marks: &RowMarks,
        older: Option<&Matches>,
    ) -> io::Result<Matches> {
        self.run(fs, (query, older), marks, &mut Scratch::new(self.rows(), &query.text))
    }

    pub(super) fn run(
        &self,
        fs: &dyn Fs,
        (query, older): (&Query, Option<&Matches>),
        marks: &RowMarks,
        scratch: &mut Scratch,
    ) -> io::Result<Matches> {
        marks.check(self)?;
        let mut index = self.open(fs)?;
        self.run_on(&mut Source::File(index.as_mut()), (query, older), marks, scratch)
    }

    pub(super) fn run_on(
        &self,
        index: &mut Source<'_>,
        (query, older): (&Query, Option<&Matches>),
        marks: &RowMarks,
        scratch: &mut Scratch,
    ) -> io::Result<Matches> {
        marks.check(self)?;
        let filter = Filter::of(query);
        let older = older.filter(|older| older.catalogue == *self).map(|older| &older.basis);
        let is_text_met = if let Some(older) = older.filter(|older| older.holds(filter, &scratch.terms)) {
            scratch.kept = older.rows.clone();
            older.terms == scratch.terms
        } else {
            keep_by_facts(index, self.head, filter, scratch)?;
            scratch.terms.is_empty()
        };
        if !is_text_met {
            keep_by_texts(index, self.head, scratch)?;
        }
        let basis = Basis { filter, terms: scratch.terms.clone(), rows: scratch.kept.clone() };
        if query.is_one_per_game {
            let regions = regions_shown(query.region_first);
            one_per_game(index, self.head, &regions, marks, scratch)?;
        }
        let (any, installed) = (scratch.kept.len(), scratch.kept.shared(&marks.installed));
        let counts = Counts { any, installed, not_installed: any - installed };
        if query.presence != Presence::Any {
            scratch.kept.keep(&marks.installed, query.presence == Presence::Installed);
        }
        let rows = ordered(index, self.head, query.sort, scratch)?;
        Ok(Matches { catalogue: *self, basis, rows, counts })
    }
}

impl Loaded {
    /// Queries the index in memory, narrowing `older` where possible.
    pub fn query_from(
        self: &Arc<Loaded>,
        query: &Query,
        marks: &RowMarks,
        older: Option<&Matches>,
    ) -> io::Result<Matches> {
        let catalogue = self.catalogue();
        let mut scratch = Scratch::new(catalogue.rows(), &query.text);
        catalogue.run_on(&mut self.source(), (query, older), marks, &mut scratch)
    }
}

/// Keeps the rows whose packed facts pass `filter`.
fn keep_by_facts(index: &mut Source<'_>, head: Head, filter: Filter, scratch: &mut Scratch) -> io::Result<()> {
    let Scratch { chunk, kept, .. } = scratch;
    section(index, FACTS_AT, head.rows(), FACTS_BYTES, chunk, |row, record| {
        if u32_le(record, 0).is_some_and(|facts| filter.keeps(facts)) {
            kept.insert(row);
        }
    })
}

/// Drops the kept rows whose texts lack a word.
fn keep_by_texts(index: &mut Source<'_>, head: Head, scratch: &mut Scratch) -> io::Result<()> {
    let Scratch { chunk, kept, terms } = scratch;
    let mut row = 0;
    lines(
        index,
        head.texts(),
        chunk,
        |_| {},
        |piece| {
            let Piece::Line { bytes, .. } = piece else { return Err(changed()) };
            if kept.contains(row) && !std::str::from_utf8(bytes).is_ok_and(|texts| terms.matches_plain(texts)) {
                kept.remove(row);
            }
            row += 1;
            Ok(())
        },
    )?;
    if row == head.rows() { Ok(()) } else { Err(changed()) }
}

/// Region numbers in the order their copies are shown.
fn regions_shown(first: Option<&str>) -> [Option<u8>; 2 + REGIONS_FIRST.len()] {
    let [second, third, fourth] = REGIONS_FIRST.map(region_number);
    [first.and_then(region_number), Some(REGION_FREE), second, third, fourth]
}

/// Of each game's kept copies, leaves the one to show.
fn one_per_game(
    index: &mut Source<'_>,
    head: Head,
    regions: &[Option<u8>],
    marks: &RowMarks,
    scratch: &mut Scratch,
) -> io::Result<()> {
    let Scratch { chunk, kept, .. } = scratch;
    // Lower is better; the first of equals stays.
    let standing = |row: usize, region: u8| {
        let has_region = regions.iter().map(|shown| *shown == Some(region));
        let ranks = [marks.installed.contains(row), marks.listed.contains(row)].into_iter().chain(has_region);
        ranks.zip(0..).find(|(is_met, _)| *is_met).map_or(usize::MAX, |(_, rank)| rank)
    };
    let mut best: Option<(usize, usize)> = None;
    section(index, head.editions_at(), head.rows(), EDITION_BYTES, chunk, |_, record| {
        let Some(edition) = Edition::of_bytes(record) else { return };
        if edition.is_first {
            best = None;
        }
        let row = usize::from(edition.row);
        if !kept.contains(row) {
            return;
        }
        let own = standing(row, edition.region);
        match best {
            Some((_, held)) if held <= own => kept.remove(row),
            _ => {
                if let Some((older, _)) = best.replace((row, own)) {
                    kept.remove(older);
                }
            }
        }
    })
}

/// The kept rows in the order of `sort`.
fn ordered(index: &mut Source<'_>, head: Head, sort: Sort, scratch: &mut Scratch) -> io::Result<Vec<u16>> {
    let Scratch { chunk, kept, .. } = scratch;
    let count = kept.len();
    let mut rows: Vec<u16> = Vec::new();
    rows.try_reserve_exact(count).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    let keyed = head.keyed.of(sort.key);
    let mut split = 0;
    section(index, head.order_at(sort.key), head.rows(), RANK_BYTES, chunk, |place, record| {
        let row = u16_le(record, 0).filter(|row| kept.contains(usize::from(*row)));
        if let Some(row) = row.filter(|_| rows.len() < count) {
            rows.push(row);
            split += usize::from(place < keyed);
        }
    })?;
    if rows.len() != count {
        return Err(Failure::InvalidData.invalid());
    }
    // Rows without the value stay last when the order turns.
    if sort.is_descending {
        rows[..split].reverse();
    }
    Ok(rows)
}

/// The rows a query's facts and words keep, every copy.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Basis {
    filter: Filter,
    terms: Terms,
    rows: RowSet,
}

impl Basis {
    /// Whether all that `filter` and `terms` keep is here.
    fn holds(&self, filter: Filter, terms: &Terms) -> bool {
        self.filter == filter && terms.narrows(&self.terms)
    }
}

/// The rows a query kept, in its order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matches {
    catalogue: Catalogue,
    /// Before one copy per game was left.
    basis: Basis,
    rows: Vec<u16>,
    counts: Counts,
}

/// A game in a window, installed or listed here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub game: Game,
    /// A title with this exact ID is installed.
    pub is_installed: bool,
    /// It is on Play later.
    pub is_listed: bool,
}

impl Matches {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// What each installed filter keeps, whichever the query had.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// The bytes it holds besides its own size.
    pub fn bytes(&self) -> usize {
        self.rows.capacity() * size_of::<u16>() + self.basis.rows.bytes() + self.basis.terms.bytes()
    }

    pub fn catalogue(&self) -> Catalogue {
        self.catalogue
    }

    /// Where game `id` stands among these rows, if kept.
    pub fn place_of(&self, fs: &dyn Fs, loaded: Option<&Arc<Loaded>>, id: u64) -> io::Result<Option<usize>> {
        if self.rows.is_empty() {
            return Ok(None);
        }
        let mut found = None;
        let mut chunk = vec![0; CHUNK_BYTES];
        let mut scan = |source: &mut Source<'_>| {
            let at = self.catalogue.head.places_at();
            section(source, at, self.catalogue.rows(), PLACE_BYTES, &mut chunk, |row, record| {
                if found.is_none() && Place::of_bytes(record).is_some_and(|place| place.id == id) {
                    found = u16::try_from(row).ok();
                }
            })
        };
        match loaded.filter(|loaded| loaded.catalogue() == self.catalogue) {
            Some(loaded) => scan(&mut loaded.source())?,
            None => scan(&mut Source::File(self.catalogue.open(fs)?.as_mut()))?,
        }
        Ok(found.and_then(|row| self.rows.iter().position(|each| *each == row)))
    }

    /// Up to `count` games from place `first`; none past it.
    pub fn window(&self, fs: &dyn Fs, marks: &RowMarks, first: usize, count: usize) -> io::Result<Vec<Shown>> {
        self.read(fs, marks, first, count)?.collect()
    }

    /// The same, read one by one as they are taken.
    pub fn read(&self, fs: &dyn Fs, marks: &RowMarks, first: usize, count: usize) -> io::Result<Reading> {
        self.read_with(fs, None, marks, first, count)
    }

    /// As `read`, taking row places from `loaded` when fresh.
    pub fn read_with(
        &self,
        fs: &dyn Fs,
        loaded: Option<&Arc<Loaded>>,
        marks: &RowMarks,
        first: usize,
        count: usize,
    ) -> io::Result<Reading> {
        let rest = self.rows.get(first..).unwrap_or_default();
        let rows = &rest[..count.min(rest.len())];
        if rows.is_empty() {
            return Ok(Reading { files: None, rows: Vec::new().into_iter() });
        }
        marks.check(&self.catalogue)?;
        let index = match loaded.filter(|loaded| loaded.catalogue() == self.catalogue) {
            Some(loaded) => {
                if !loaded.is_table_fresh(fs)? {
                    return Err(changed());
                }
                Held::Loaded(loaded.clone())
            }
            None => Held::File(self.catalogue.open(fs)?),
        };
        let files = Files { index, table: Lines::open(fs, self.catalogue.head)? };
        let marked = |row: &u16| {
            let at = usize::from(*row);
            (*row, marks.installed.contains(at), marks.listed.contains(at))
        };
        let rows: Vec<_> = rows.iter().map(marked).collect();
        Ok(Reading { files: Some(files), rows: rows.into_iter() })
    }
}

/// An open index file, or bytes held.
enum Held {
    File(Box<dyn FileRead>),
    Loaded(Arc<Loaded>),
}

/// The index and the table, open.
struct Files {
    index: Held,
    table: Lines,
}

impl Files {
    fn game(&mut self, row: u16) -> io::Result<Game> {
        let mut record = [0; PLACE_BYTES];
        let at = self.table.head().places_at() + (usize::from(row) * PLACE_BYTES) as u64;
        match &mut self.index {
            Held::File(file) => Source::File(file.as_mut()).read_exact(at, &mut record)?,
            Held::Loaded(loaded) => loaded.source().read_exact(at, &mut record)?,
        }
        self.table.game(Place::of_bytes(&record).ok_or_else(changed)?)
    }
}

/// A window's games, each read when it is taken.
pub struct Reading {
    /// None for an empty window.
    files: Option<Files>,
    /// Row, installed, listed.
    rows: vec::IntoIter<(u16, bool, bool)>,
}

impl Iterator for Reading {
    type Item = io::Result<Shown>;

    fn next(&mut self) -> Option<io::Result<Shown>> {
        let (row, is_installed, is_listed) = self.rows.next()?;
        let game = self.files.as_mut()?.game(row);
        Some(game.map(|game| Shown { game, is_installed, is_listed }))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.rows.size_hint()
    }
}
