//! The Music search, typed over the folder or the view.

use ui::model::MusicView;
use ui::screens::FILE_LIST_ROWS;

use super::State;
use super::list::Row;
use super::options::ListPage;
use super::views::Location;
use crate::nav::typing::Searches;
use crate::nav::{Effect, RowCursor};

/// The search and the row that Cancel puts back.
pub(super) struct Before {
    text: String,
    cursor: RowCursor,
    /// Where it was typed; elsewhere nothing comes back.
    folder: String,
    location: Location,
}

impl Searches for State {
    fn begin_search(&mut self) -> String {
        let text = self.search.text().to_string();
        let (folder, location) = (self.folder.clone(), self.location.clone());
        self.before = Some(Before { text: text.clone(), cursor: self.cursor, folder, location });
        text
    }

    fn search_for(&mut self, text: &str) {
        if self.search.set(text) {
            self.rebuild_rows();
            self.cursor = RowCursor::default();
            self.list_page = ListPage::Browse;
        }
    }

    fn end_search(&mut self, is_kept: bool) {
        let Some(before) = self.before.take().filter(|_| !is_kept) else { return };
        if (&before.folder, &before.location) != (&self.folder, &self.location) {
            return;
        }
        self.search_for(&before.text);
        self.cursor = before.cursor;
        self.cursor.fit(self.list_rows(), FILE_LIST_ROWS);
    }
}

impl State {
    pub(super) fn is_searching(&self) -> bool {
        self.search.is_active()
    }

    /// Fills the folder's rows or the view's by the search.
    fn rebuild_rows(&mut self) {
        if self.music_view == MusicView::Folders {
            self.rebuild_view();
        } else {
            self.rebuild_library_view();
        }
    }

    /// Rows in the folder or the view on screen.
    fn list_rows(&self) -> usize {
        if self.music_view == MusicView::Folders { self.rows() } else { self.view_rows.len() }
    }

    /// Clears the active search; true when a search was active.
    pub(super) fn clear_search(&mut self) -> bool {
        if self.music_view != MusicView::Folders {
            let was_on = self.search.clear();
            if was_on {
                self.resort_library_keeping_cursor();
            }
            return was_on;
        }
        let kept = self.row(self.cursor.cursor()).map(Row::id);
        let was_on = self.search.clear();
        if was_on {
            self.rebuild_view();
            let total = self.rows();
            if let Some(id) = kept
                && let Some(at) = (0..total).find(|&i| self.row(i).is_some_and(|entry| entry.id() == id))
            {
                self.cursor.jump(at, total, FILE_LIST_ROWS);
            } else {
                self.cursor.fit(total, FILE_LIST_ROWS);
            }
        }
        was_on
    }

    /// Header magnifier clears an active search, else opens search.
    pub(super) fn search_touched(&mut self) -> Effect {
        if self.clear_search() { Effect::None } else { Effect::Search }
    }
}
