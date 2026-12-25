//! The Titles search, typed on the system keyboard.

use std::mem;

use ui::Label;
use ui::model::Search;

use super::page::Page;
use super::{Effect, RowCursor, State};
use crate::language;
use crate::nav::TextInput;

/// The search, and whether its keyboard is open.
#[derive(Default)]
pub(super) struct Narrowed {
    pub(super) text: Search,
    is_typing: bool,
}

impl State {
    pub(super) fn is_searching(&self) -> bool {
        self.search.text.is_active()
    }

    /// Opens the keyboard, holding the search so far.
    pub(super) fn ask_search(&mut self) -> Effect {
        self.search.is_typing = true;
        let hint = language::text(Label::KeyboardSearch);
        Effect::Type(TextInput { hint, initial: self.search.text.text().to_string() })
    }

    /// The control clears a search, else asks for one.
    pub(super) fn search_touched(&mut self) -> Effect {
        if self.clear_search() { Effect::None } else { self.ask_search() }
    }

    /// Whether the keyboard that closed was the search's.
    pub fn take_typing(&mut self) -> bool {
        mem::take(&mut self.search.is_typing)
    }

    /// Narrows to the text, from the top; none changes nothing.
    pub fn typed(&mut self, text: Option<String>) {
        let Some(text) = text else { return };
        self.search.text.set(&text);
        self.title = RowCursor::default();
        self.selected = None;
        self.page = Page::Panel;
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
