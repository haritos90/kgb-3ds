//! The Files tab's search: the folder narrowed by name.

use std::collections::BTreeSet;
use std::mem;

use server::platform::Entry;
use ui::model::Search;
use ui::screens::FILE_LIST_ROWS;

use super::{Effect, Page, RowCursor, State};
use crate::nav::typing::Searches;

/// What narrows the folder, and the listing it narrows.
#[derive(Default)]
pub(super) struct Narrowed {
    text: Search,
    /// The whole folder, while a search leaves fewer in `State::entries`.
    all: Vec<Entry>,
    /// What it was before the keys opened.
    before: Option<Before>,
}

/// The search, row and marks that Cancel puts back.
struct Before {
    text: String,
    file: RowCursor,
    name: Option<String>,
    marked: BTreeSet<String>,
}

impl Narrowed {
    pub(super) fn text(&self) -> &str {
        self.text.text()
    }
}

impl Searches for State {
    fn begin_search(&mut self) -> String {
        let text = self.search.text().to_string();
        let marked = self.manager.marked.clone();
        self.search.before = Some(Before { text: text.clone(), file: self.file, name: self.cursor_name(), marked });
        text
    }

    fn search_for(&mut self, text: &str) {
        let was_on = self.is_searching();
        if !self.search.text.set(text) {
            return;
        }
        if !was_on {
            self.search.all = mem::take(&mut self.entries);
        }
        // What a longer text hid comes back with its mark.
        if let Some(before) = &self.search.before {
            self.manager.marked.clone_from(&before.marked);
        }
        self.narrow();
        self.file = RowCursor::default();
        self.page = Page::List;
    }

    fn end_search(&mut self, is_kept: bool) {
        let Some(before) = self.search.before.take().filter(|_| !is_kept) else { return };
        self.search_for(&before.text);
        self.manager.marked = before.marked;
        self.manager.keep_marks(&self.entries);
        self.file = before.file;
        self.file.fit(self.entries.len(), FILE_LIST_ROWS);
        self.follow(before.name);
    }
}

impl State {
    pub(super) fn is_searching(&self) -> bool {
        self.search.text.is_active()
    }

    /// The folder's entries, whatever the search hides.
    pub(super) fn listed(&self) -> &[Entry] {
        if self.is_searching() { &self.search.all } else { &self.entries }
    }

    /// The control clears a search, else asks for one.
    pub(super) fn search_touched(&mut self) -> Effect {
        if self.clear_search() { Effect::None } else { Effect::Search }
    }

    /// Shows the whole folder; true when a search was on.
    pub(super) fn clear_search(&mut self) -> bool {
        let name = self.cursor_name();
        let was_on = self.search.text.clear();
        if was_on {
            self.narrow();
            self.follow(name);
        }
        was_on
    }

    /// Forgets the search, as a folder opens.
    pub(super) fn drop_search(&mut self) {
        self.search = Narrowed::default();
    }

    /// Takes a fresh listing, narrowed when a search is on.
    pub(super) fn take_listing(&mut self, entries: Vec<Entry>) {
        if self.is_searching() {
            self.search.all = entries;
            self.narrow();
        } else {
            self.entries = entries;
        }
    }

    /// Puts known sizes and dates on every entry.
    pub(super) fn apply_details(&mut self) {
        self.details.fill(&mut self.entries);
        self.details.fill(&mut self.search.all);
    }

    /// Takes known sizes and dates off the entries picked.
    pub(super) fn forget_details(&mut self, is_forgotten: impl Fn(&str) -> bool) {
        self.details.forget(&is_forgotten);
        // `merge` takes a time still there for the card's.
        let entries = self.entries.iter_mut().chain(&mut self.search.all);
        entries.filter(|entry| is_forgotten(&entry.name)).for_each(|entry| entry.mtime = None);
    }

    /// Orders the folder, narrowed or whole, by the layout.
    pub(super) fn order_all(&mut self) {
        self.layout.order.apply(&mut self.entries);
        self.layout.order.apply(&mut self.search.all);
    }

    /// Shows what the search finds; other marks go.
    fn narrow(&mut self) {
        let text = &self.search.text;
        if text.is_active() {
            self.entries = self.search.all.iter().filter(|entry| text.matches(&[&entry.name])).cloned().collect();
        } else {
            self.entries = mem::take(&mut self.search.all);
        }
        self.manager.keep_marks(&self.entries);
        self.find_pictures();
    }
}

#[cfg(test)]
mod tests;
