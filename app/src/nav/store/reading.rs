//! Reads the games and Play later, off the screen thread.

use std::io;
use std::sync::Arc;

use server::failure::Result;
use server::games::play_later;
use server::games::{Found, Overtaken, SearchFs, TitleIds};
use server::platform::Fs;
use server::state::Note;
use server::storage::{GAMES_FILE, PLAY_LATER_FILE};
use server::store::Filter;
use server::store::catalog::cache_fs::{BOOKMARKS_FILE, StoreCacheFs};
use server::store::catalog::{BookmarkKey, Bookmarks, StorePlatform};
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
    /// None while no title is listed.
    pub installed: Option<Arc<TitleIds>>,
}

/// A row, and when it joined Play later.
#[derive(Clone, Debug)]
pub struct Line {
    pub row: Row,
    pub added: Option<u64>,
    /// What Play later is still to hold of it.
    pub wanted: Option<bool>,
    /// No title was listed: the game may be installed.
    pub is_unmarked: bool,
}

impl Line {
    /// It is on Play later, or about to be.
    pub fn is_listed(&self) -> bool {
        self.wanted.unwrap_or_else(|| self.row.is_listed())
    }
}

/// A reading that failed, and the file it failed on.
pub struct Unread {
    pub file: &'static str,
    pub error: io::Error,
}

/// A view's rows, and a window of them as read.
pub struct Answer {
    pub rows: Rows,
    /// The place of the window's first row.
    pub first: usize,
    pub window: Vec<Line>,
    /// Where a sought game stood among `rows`, if found.
    pub found: Option<usize>,
    /// The table waits for its index.
    pub is_unindexed: bool,
    /// Why no row tells whether it is on Play later.
    pub unlisted: Option<Unread>,
}

/// Where a window of `count` rows around `at` starts.
fn start(at: usize, count: usize, total: usize) -> usize {
    at.saturating_sub(count / 2).min(total.saturating_sub(count))
}

impl Source {
    pub fn of(app: &App, installed: Option<Arc<TitleIds>>) -> Source {
        Source { fs: app.sd.clone(), shelf: app.state.shelf(), installed }
    }

    /// The same for a search that ends once `overtaken`.
    pub fn until(self, overtaken: Overtaken) -> Source {
        Source { fs: Arc::new(SearchFs::new(self.fs, overtaken)), ..self }
    }

    /// The installed titles, as far as they are listed.
    fn installed(&self) -> Arc<TitleIds> {
        self.installed.clone().unwrap_or_default()
    }

    /// Why Play later cannot be read; `known` rows need none.
    fn unlisted(&self, view: &View, known: bool) -> Option<Unread> {
        let fs = self.fs.as_ref();
        let listed = match view.filter {
            Filter::PlayLater if known => return None,
            Filter::PlayLater => play_later::ids(fs).map(drop),
            _ => self.shelf.listed(fs).map(drop),
        };
        listed.err().map(|error| Unread { file: PLAY_LATER_FILE, error })
    }

    /// Browses `view` unless `known`, then reads around `at` or `seek`.
    pub fn read(
        &self,
        view: &View,
        (known, older): (Option<Rows>, Option<&Rows>),
        at: usize,
        count: usize,
        seek: Option<u64>,
    ) -> std::result::Result<Answer, Unread> {
        let mut unlisted = self.unlisted(view, known.is_some());
        if let Some(unread) = unlisted.take_if(|_| view.filter == Filter::PlayLater) {
            return Err(unread);
        }
        let answer =
            self.browse(view, (known, older), at, count, seek).map_err(|error| Unread { file: GAMES_FILE, error })?;
        Ok(Answer { unlisted, ..answer })
    }

    fn browse(
        &self,
        view: &View,
        (known, older): (Option<Rows>, Option<&Rows>),
        at: usize,
        count: usize,
        seek: Option<u64>,
    ) -> io::Result<Answer> {
        let fs = self.fs.as_ref();
        let ask = || games::browse_from(&self.shelf, fs, view, &self.installed(), older);
        let rows = known.map_or_else(ask, Ok)?;
        let found = match seek {
            Some(id) => rows.place_of(&self.shelf, fs, id)?,
            None => None,
        };
        let first = start(found.unwrap_or(at), count, rows.len());
        let window = self.dated(rows.window_on(&self.shelf, fs, first, count)?);
        let is_unindexed = !rows.has_table() && matches!(self.shelf.games(fs), Ok(Found::Unindexed));
        Ok(Answer { rows, first, window, found, is_unindexed, unlisted: None })
    }

    /// Gives each listed row the time it was listed.
    fn dated(&self, window: Vec<Row>) -> Vec<Line> {
        let is_untold = window.iter().any(|row| row.is_listed() && row.added().is_none());
        let entries = if is_untold { play_later::entries(self.fs.as_ref()).unwrap_or_default() } else { Vec::new() };
        let added = |id: u64| entries.iter().find(|entry| entry.id == id).map(|entry| entry.added);
        let is_unmarked = self.installed.is_none();
        let line = |row: Row| Line { added: row.added().or_else(|| added(row.id())), row, wanted: None, is_unmarked };
        window.into_iter().map(line).collect()
    }

    /// Puts game `id` on Play later, or takes it off.
    pub fn mark(&self, id: u64, is_wanted: bool) -> Result<()> {
        let fs = self.fs.as_ref();
        if is_wanted {
            later::add(&self.shelf, fs, id, time::now(), &self.installed())?;
        } else {
            play_later::remove(fs, id)?;
        }
        let hex = server::title_id::hex(id).to_string();
        if let Some(key) = BookmarkKey::for_platform(StorePlatform::ThreeDs, &hex) {
            drop(StoreCacheFs::default().toggle_bookmark(fs, key, is_wanted));
        }
        Ok(())
    }

    /// Loads the games index into memory for `turn`.
    pub fn load_index(&self, turn: u32) -> io::Result<bool> {
        self.shelf.load_index(self.fs.as_ref(), turn)
    }

    /// Loads the games index, refusing sizes past `limit`.
    #[cfg(test)]
    pub fn load_index_within(&self, turn: u32, limit: usize) -> io::Result<bool> {
        self.shelf.load_index_within(self.fs.as_ref(), turn, limit)
    }
}

/// Result of loading or updating cross-platform Play later bookmarks.
pub enum BookmarkOutcome {
    Updated(Bookmarks, u32),
    Full,
    Failed(io::Error),
}

/// Loads cross-platform Play later bookmarks, migrating legacy files.
#[optimize(size)]
pub fn load_bookmarks(fs: &dyn Fs) -> BookmarkOutcome {
    match StoreCacheFs::default().load_bookmarks_with_turn(fs) {
        Ok((bookmarks, turn)) => BookmarkOutcome::Updated(bookmarks, turn),
        Err(err) => BookmarkOutcome::Failed(err),
    }
}

/// Toggles one cross-platform Play later bookmark on SD.
#[optimize(size)]
pub fn toggle_bookmark(fs: &dyn Fs, key: BookmarkKey, is_wanted: bool) -> BookmarkOutcome {
    match StoreCacheFs::default().toggle_bookmark_with_turn(fs, key, is_wanted) {
        Ok(Ok((bookmarks, turn))) => BookmarkOutcome::Updated(bookmarks, turn),
        Ok(Err(_)) => BookmarkOutcome::Full,
        Err(err) => BookmarkOutcome::Failed(err),
    }
}

/// Flushes pending retro bookmark toggles when closing KGB.
#[optimize(size)]
pub fn flush_bookmarks(app: &App, pending: impl IntoIterator<Item = (BookmarkKey, bool)>) {
    let fs = app.sd.as_ref();
    for (key, wanted) in pending {
        if let BookmarkOutcome::Failed(err) = toggle_bookmark(fs, key, wanted) {
            app.state.log(Note::save_failed(BOOKMARKS_FILE, err));
        }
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
