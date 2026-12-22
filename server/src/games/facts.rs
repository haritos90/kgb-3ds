//! What the games table says of the installed titles.

use std::io;
use std::sync::Arc;

use super::index::Stamp;
use super::row::Row;
use super::{CHUNK_BYTES, scan};
use crate::catalog::{Class, Known, Listed, Store};
use crate::platform::{FileRead, Fs};
use crate::storage::GAMES_FILE;
use crate::time::DAY_SECONDS;
use crate::title_id;

/// The two counts an `Arc` keeps beside its text.
const ARC_COUNTS_BYTES: usize = 2 * size_of::<usize>();

/// What the table's row says of a title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub kind: Listed,
    /// The newest update's and DLC's versions.
    pub known: Known,
    /// Seconds from 1970 to midnight of the release day.
    pub released: Option<u64>,
    pub store: Store,
    /// Empty when the table names none.
    pub publisher: Arc<str>,
}

/// A row kept, by its title ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    id: u64,
    kind: Listed,
    known: Known,
    /// Days from 1970.
    released: Option<u16>,
    store: Store,
    /// Its place in `publishers`.
    publisher: u16,
}

/// The table's rows for the titles asked about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The table as read; none without one.
    table: Option<Stamp>,
    /// The table was read whole; else it tells nothing.
    is_read: bool,
    /// The low halves asked for, sorted.
    asked: Vec<u32>,
    /// Their rows, by low half.
    rows: Vec<Kept>,
    /// Each publisher of `rows` once.
    publishers: Vec<Arc<str>>,
}

impl Facts {
    /// One pass over the table; an unreadable one tells nothing.
    pub fn read(fs: &dyn Fs, ids: impl IntoIterator<Item = u64>) -> io::Result<Facts> {
        let mut facts = Facts { table: Stamp::of_table(fs)?, ..Facts::asking(ids) };
        if facts.table.is_some() {
            facts.fill(fs.open(GAMES_FILE)?.as_mut())?;
        }
        Ok(facts)
    }

    /// No rows yet, for the titles `ids`.
    fn asking(ids: impl IntoIterator<Item = u64>) -> Facts {
        let mut asked: Vec<u32> = ids.into_iter().map(title_id::low).collect();
        asked.sort_unstable();
        asked.dedup();
        asked.shrink_to_fit();
        Facts { asked, ..Facts::default() }
    }

    /// Keeps the rows asked for out of the table `file`.
    fn fill(&mut self, file: &mut dyn FileRead) -> io::Result<()> {
        let mut chunk = vec![0; CHUNK_BYTES];
        let read = scan::rows(
            file,
            &mut chunk,
            |_| {},
            |placed| {
                self.keep(&placed.row);
                Ok(())
            },
        );
        match read {
            Ok(_) => self.is_read = true,
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {}
            Err(error) => return Err(error),
        }
        self.rows.sort_by_key(|kept| title_id::low(kept.id));
        self.rows.shrink_to_fit();
        self.publishers.shrink_to_fit();
        Ok(())
    }

    /// Keeps `row` when it was asked about.
    fn keep(&mut self, row: &Row<'_>) {
        if !self.is_asked(row.id) {
            return;
        }
        let known = self.publishers.iter().position(|publisher| **publisher == *row.publisher);
        let publisher = known.unwrap_or_else(|| {
            self.publishers.push(row.publisher.as_ref().into());
            self.publishers.len() - 1
        });
        self.rows.push(Kept {
            id: row.id,
            kind: row.kind,
            known: row.known,
            released: row.released,
            store: row.store,
            publisher: publisher as u16,
        });
    }

    /// Whether a table was read: else nothing is known.
    pub fn has_table(&self) -> bool {
        self.is_read
    }

    /// Whether it holds today's table's rows for all `ids`.
    pub fn covers(&self, fs: &dyn Fs, ids: impl IntoIterator<Item = u64>) -> io::Result<bool> {
        let is_same = Stamp::of_table(fs)? == self.table;
        Ok(is_same && (self.table.is_none() || ids.into_iter().all(|id| self.is_asked(id))))
    }

    fn is_asked(&self, id: u64) -> bool {
        self.asked.binary_search(&title_id::low(id)).is_ok()
    }

    /// The row of `id`, else an add-on's of its family.
    pub fn of(&self, id: u64) -> Option<Fact> {
        self.kept(id).map(|kept| self.fact(kept))
    }

    fn kept(&self, id: u64) -> Option<&Kept> {
        let low = title_id::low(id);
        let start = self.rows.partition_point(|kept| title_id::low(kept.id) < low);
        let family = || self.rows[start..].iter().take_while(|kept| title_id::low(kept.id) == low);
        let own = family().find(|kept| title_id::high(kept.id) == title_id::high(id));
        own.or_else(|| family().find(|kept| kept.kind == Listed::Addon))
    }

    fn fact(&self, kept: &Kept) -> Fact {
        Fact {
            kind: kept.kind,
            known: kept.known,
            released: kept.released.map(|days| u64::from(days) * DAY_SECONDS),
            store: kept.store,
            publisher: self.publishers.get(usize::from(kept.publisher)).cloned().unwrap_or_default(),
        }
    }

    /// Whose title it is; none unless a table was asked.
    pub fn class(&self, id: u64) -> Option<Class> {
        (self.is_read && self.is_asked(id)).then(|| Class::of(self.kept(id).map(|kept| kept.kind), id))
    }

    /// Bytes it holds besides its own size.
    pub fn bytes(&self) -> usize {
        let name = |publisher: &Arc<str>| publisher.len() + ARC_COUNTS_BYTES;
        let names: usize = self.publishers.iter().map(name).sum();
        self.asked.capacity() * size_of::<u32>()
            + self.rows.capacity() * size_of::<Kept>()
            + self.publishers.capacity() * size_of::<Arc<str>>()
            + names
    }
}

#[cfg(test)]
pub(super) mod tests;
