//! The Store's search, typed over the section's list.

use std::mem;

use ui::model::StoreSection;

use super::{Chosen, Page, State};
use crate::nav::typing::Searches;
use crate::nav::{Effect, RowCursor};

/// The search and the row that Cancel puts back.
pub(super) struct Before {
    pub(super) text: String,
    /// Where it was opened from: the list or Options.
    page: Page,
    pub(super) cursor: RowCursor,
    /// The app under the cursor; games go by place.
    pub(super) selected: Option<String>,
}

impl Chosen {
    /// Notes the search, its row and the page left.
    pub(super) fn note(&mut self, page: Page, selected: Option<String>) {
        self.before = Some(Before { text: self.search.text().to_string(), page, cursor: self.cursor, selected });
    }
}

impl Searches for State {
    fn begin_search(&mut self) -> String {
        // The list stands open while it narrows.
        let page = mem::replace(&mut self.page, Page::Panel);
        match self.section {
            StoreSection::Homebrew => self.apps_mut().note_search(page),
            StoreSection::Games if self.retro.is_retro() => {
                let selected =
                    self.retro.entry_at(self.retro.chosen.cursor.cursor()).map(|entry| entry.key().to_string());
                self.retro.chosen.note(page, selected);
            }
            StoreSection::Games => {
                self.games.chosen.note(page, None);
                self.games.open_search();
            }
        }
        self.chosen().search.text().to_string()
    }

    fn search_for(&mut self, text: &str) {
        let is_changed = self.chosen_mut().search.set(text);
        match self.section {
            _ if !is_changed => {}
            StoreSection::Homebrew => self.apps_mut().go_to_top(),
            StoreSection::Games if self.retro.is_retro() => self.retro.go_to_top(),
            StoreSection::Games => self.games.go_to_top(),
        }
    }

    fn end_search(&mut self, is_kept: bool) {
        self.games.close_search();
        let Some(before) = self.chosen_mut().before.take().filter(|_| !is_kept) else { return };
        self.chosen_mut().search.set(&before.text);
        self.page = before.page;
        match self.section {
            StoreSection::Homebrew => self.apps_mut().go_back(before),
            StoreSection::Games if self.retro.is_retro() => self.retro.go_back(before),
            StoreSection::Games => self.games.go_back(before.cursor),
        }
    }
}

impl State {
    /// The control clears a search, else asks for one.
    pub(super) fn search_touched(&mut self) -> Effect {
        if self.chosen_mut().search.clear() {
            if self.is_retro() {
                self.retro.rebuild();
            }
            Effect::None
        } else {
            Effect::Search
        }
    }
}
