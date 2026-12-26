//! The Files tab's search: the folder narrowed by name.

use std::mem;

use server::platform::Entry;
use ui::Label;
use ui::model::Search;

use super::manager::Typing;
use super::{Effect, Page, RowCursor, State};
use crate::language;

/// What narrows the folder, and the listing it narrows.
#[derive(Default)]
pub(super) struct Narrowed {
    text: Search,
    /// The whole folder, while a search leaves fewer in `State::entries`.
    all: Vec<Entry>,
}

impl Narrowed {
    pub(super) fn text(&self) -> &str {
        self.text.text()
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

    /// Opens the keyboard, holding the search so far.
    pub(super) fn ask_search(&mut self) -> Effect {
        self.type_for(Typing::Search, language::text(Label::KeyboardSearch), self.search.text().to_string())
    }

    /// The control clears a search, else asks for one.
    pub(super) fn search_touched(&mut self) -> Effect {
        if self.clear_search() { Effect::None } else { self.ask_search() }
    }

    /// Narrows the folder to `text`, from the top.
    pub(super) fn search_for(&mut self, text: &str) {
        if !self.is_searching() {
            self.search.all = mem::take(&mut self.entries);
        }
        self.search.text.set(text);
        self.narrow();
        self.file = RowCursor::default();
        self.page = Page::List;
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
