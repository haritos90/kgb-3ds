//! Sets of rows: the installed and the listed.

use std::io;
use std::sync::Arc;

use super::index::{Catalogue, Loaded, PLACE_BYTES, Place, Source, changed, section};
use super::{CHUNK_BYTES, TitleIds};
use crate::platform::Fs;

/// Rows a word of a set marks.
const WORD_BITS: usize = u64::BITS as usize;

/// A set of rows, a bit each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RowSet {
    words: Vec<u64>,
}

impl RowSet {
    /// The bytes a set over `rows` takes.
    pub(super) const fn bytes_for(rows: usize) -> usize {
        rows.div_ceil(WORD_BITS) * size_of::<u64>()
    }

    pub(super) fn new(rows: usize) -> RowSet {
        RowSet { words: vec![0; rows.div_ceil(WORD_BITS)] }
    }

    pub(super) fn insert(&mut self, row: usize) {
        if let Some(word) = self.words.get_mut(row / WORD_BITS) {
            *word |= 1 << (row % WORD_BITS);
        }
    }

    pub(super) fn remove(&mut self, row: usize) {
        if let Some(word) = self.words.get_mut(row / WORD_BITS) {
            *word &= !(1 << (row % WORD_BITS));
        }
    }

    pub(super) fn contains(&self, row: usize) -> bool {
        self.words.get(row / WORD_BITS).is_some_and(|word| word >> (row % WORD_BITS) & 1 != 0)
    }

    pub(super) fn len(&self) -> usize {
        self.words.iter().map(|word| word.count_ones() as usize).sum()
    }

    /// How many of its rows `other` has too.
    pub(super) fn shared(&self, other: &RowSet) -> usize {
        self.words.iter().zip(&other.words).map(|(word, other)| (word & other).count_ones() as usize).sum()
    }

    /// Keeps the rows `other` has too, or those it lacks.
    pub(super) fn keep(&mut self, other: &RowSet, is_in: bool) {
        let flip = if is_in { 0 } else { u64::MAX };
        self.words.iter_mut().zip(&other.words).for_each(|(word, other)| *word &= other ^ flip);
    }

    /// The bytes it holds besides its own size.
    pub(super) fn bytes(&self) -> usize {
        self.words.capacity() * size_of::<u64>()
    }
}

/// The rows installed here, and those on Play later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowMarks {
    /// The SHA-256 of the table whose rows these are.
    table: [u8; 32],
    pub(super) installed: RowSet,
    pub(super) listed: RowSet,
}

impl RowMarks {
    /// The most bytes the marks of `rows` rows take.
    pub const fn bytes_for(rows: usize) -> usize {
        2 * RowSet::bytes_for(rows)
    }

    /// The bytes it holds besides its own size.
    pub fn bytes(&self) -> usize {
        self.installed.bytes() + self.listed.bytes()
    }

    /// Fails as changed unless these are `catalogue`'s rows.
    pub(super) fn check(&self, catalogue: &Catalogue) -> io::Result<()> {
        if self.table == catalogue.sha256() { Ok(()) } else { Err(changed()) }
    }
}

impl Catalogue {
    /// Finds the rows of `installed` and of `listed` titles.
    pub fn marks(&self, fs: &dyn Fs, installed: &TitleIds, listed: &TitleIds) -> io::Result<RowMarks> {
        let mut index = self.open(fs)?;
        self.marks_from(&mut Source::File(index.as_mut()), installed, listed)
    }

    fn marks_from(&self, index: &mut Source<'_>, installed: &TitleIds, listed: &TitleIds) -> io::Result<RowMarks> {
        let rows = self.rows();
        let mut marks = RowMarks { table: self.sha256(), installed: RowSet::new(rows), listed: RowSet::new(rows) };
        let mut chunk = vec![0; CHUNK_BYTES];
        section(index, self.head.places_at(), rows, PLACE_BYTES, &mut chunk, |row, record| {
            let Some(place) = Place::of_bytes(record) else { return };
            if installed.contains(place.id) {
                marks.installed.insert(row);
            }
            if listed.contains(place.id) {
                marks.listed.insert(row);
            }
        })?;
        Ok(marks)
    }
}

impl Loaded {
    /// Finds the rows of `installed` and `listed` in memory.
    pub fn marks(self: &Arc<Loaded>, installed: &TitleIds, listed: &TitleIds) -> io::Result<RowMarks> {
        self.catalogue().marks_from(&mut self.source(), installed, listed)
    }
}
