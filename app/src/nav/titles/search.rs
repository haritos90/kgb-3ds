//! The Titles search, typed over its list.

use ui::Label;
use ui::model::Search;

use super::page::Page;
use super::{Effect, RowCursor, RowId, State};
use crate::nav::typing::Searches;

/// The search, and what it was before the keys opened.
#[derive(Default)]
pub(super) struct Narrowed {
    pub(super) text: Search,
    before: Option<Before>,
}

/// The search and the row that Cancel puts back.
struct Before {
    text: String,
    title: RowCursor,
    selected: Option<RowId>,
}

impl Searches for State {
    fn begin_search(&mut self) -> String {
        let text = self.search.text.text().to_string();
        self.search.before = Some(Before { text: text.clone(), title: self.title, selected: self.selected.clone() });
        text
    }

    fn search_for(&mut self, text: &str) {
        if self.search.text.set(text) {
            self.title = RowCursor::default();
            self.selected = None;
            self.page = Page::Panel;
        }
    }

    fn end_search(&mut self, is_kept: bool) {
        if let Some(before) = self.search.before.take().filter(|_| !is_kept) {
            self.search.text.set(&before.text);
            (self.title, self.selected) = (before.title, before.selected);
        }
    }
}

impl State {
    pub(super) fn is_searching(&self) -> bool {
        self.search.text.is_active()
    }

    /// The control clears a search, else asks for one.
    pub(super) fn search_touched(&mut self) -> Effect {
        if self.clear_search() { Effect::None } else { Effect::Search }
    }

    /// What an empty list says.
    pub(super) fn empty_label(&self, is_loaded: bool) -> Label {
        match (is_loaded, self.is_searching()) {
            (false, _) => Label::EmptyLoading,
            // What is missing may be there.
            (true, _) if self.is_nand_unread => Label::EmptyNandUnread,
            (true, true) => Label::EmptyNoMatch,
            (true, false) => Label::EmptyNoTitles,
        }
    }

    /// Shows every title again; true when a search was on.
    pub(super) fn clear_search(&mut self) -> bool {
        self.search.text.clear()
    }
}

#[cfg(test)]
mod tests;
