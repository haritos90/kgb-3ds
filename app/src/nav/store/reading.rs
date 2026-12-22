//! Reads the games and Play later, off the screen thread.

use std::io;
use std::sync::Arc;

use server::failure::Result;
use server::games::play_later;
use server::games::{Found, TitleIds};
use server::platform::Fs;
use server::store::games::{self, Row, Rows, View};
use server::store::later;
use server::store::shelf::Shelf;
use server::time;

use crate::app::App;

/// The card, and what is shared of its games.
#[derive(Clone)]
pub struct Source {
    pub fs: Arc<dyn Fs>,
    pub shelf: Arc<Shelf>,
    pub installed: Arc<TitleIds>,
}

/// A row, and when it joined Play later.
#[derive(Clone, Debug)]
pub struct Line {
    pub row: Row,
    pub added: Option<u64>,
}

/// A view's rows, and a window of them as read.
pub struct Answer {
    pub rows: Rows,
    /// The place of the window's first row.
    pub first: usize,
    pub window: Vec<Line>,
    /// The table waits for its index.
    pub is_unindexed: bool,
}

/// Where a window of `count` rows around `at` starts.
fn start(at: usize, count: usize, total: usize) -> usize {
    at.saturating_sub(count / 2).min(total.saturating_sub(count))
}

impl Source {
    pub fn of(app: &App, installed: Arc<TitleIds>) -> Source {
        Source { fs: app.sd.clone(), shelf: app.state.shelf(), installed }
    }

    /// Browses `view` unless `known`, then reads around `at`.
    pub fn read(&self, view: &View, known: Option<Rows>, at: usize, count: usize) -> io::Result<Answer> {
        let fs = self.fs.as_ref();
        let rows = known.map_or_else(|| games::browse(&self.shelf, fs, view, &self.installed), Ok)?;
        let first = start(at, count, rows.len());
        let window = self.dated(rows.window(fs, first, count)?)?;
        let is_unindexed = !rows.has_table() && matches!(self.shelf.games(fs), Ok(Found::Unindexed));
        Ok(Answer { rows, first, window, is_unindexed })
    }

    /// Gives each listed row the time it was listed.
    fn dated(&self, window: Vec<Row>) -> io::Result<Vec<Line>> {
        let is_untold = window.iter().any(|row| row.is_listed() && row.added().is_none());
        let entries = if is_untold { play_later::entries(self.fs.as_ref())? } else { Vec::new() };
        let added = |id: u64| entries.iter().find(|entry| entry.id == id).map(|entry| entry.added);
        let line = |row: Row| Line { added: row.added().or_else(|| added(row.id())), row };
        Ok(window.into_iter().map(line).collect())
    }

    /// Puts game `id` on Play later, or takes it off.
    pub fn mark(&self, id: u64, is_wanted: bool) -> Result<()> {
        let fs = self.fs.as_ref();
        if is_wanted {
            later::add(&self.shelf, fs, id, time::now(), &self.installed)?;
        } else {
            play_later::remove(fs, id)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_centres_on_its_row_and_stays_in_the_list() {
        for (at, total, wanted) in [(0, 100, 0), (11, 100, 0), (12, 100, 0), (50, 100, 38), (99, 100, 76), (3, 9, 0)] {
            assert_eq!(start(at, 24, total), wanted, "{at} of {total}");
        }
        assert_eq!(start(7, 24, 0), 0);
    }
}
