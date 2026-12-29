//! Replace mode: typing writes over letters; Backspace puts them back.

use super::super::history::Join;
use super::super::{Document, clusters};
use super::cursor::Cursor;
use super::insert::{Insert, type_key};
use super::{Vim, VimKey};
use crate::model::VimMode;

/// What each key of a stay in Replace wrote over.
#[derive(Clone, Debug, Default)]
pub struct Replaced {
    /// The letters written over, one after another.
    letters: String,
    /// Per key: its letters' end, and the bytes it typed.
    keys: Vec<(usize, usize)>,
}

impl Replaced {
    fn push(&mut self, over: &str, typed: usize) {
        self.letters.push_str(over);
        self.keys.push((self.letters.len(), typed));
    }

    /// The last key's letters and its typed bytes, taken off.
    fn pop(&mut self) -> Option<(String, usize)> {
        let (end, typed) = self.keys.pop()?;
        let start = self.keys.last().map_or(0, |(end, _)| *end);
        let over = self.letters[start..end].to_string();
        self.letters.truncate(start);
        Some((over, typed))
    }

    /// Keys of the stay that wrote, newest last.
    pub fn keys(&self) -> usize {
        self.keys.len()
    }

    pub fn held_bytes(&self) -> usize {
        self.letters.capacity() + self.keys.capacity() * size_of::<(usize, usize)>()
    }
}

impl Vim {
    /// `R`: Replace mode; the count repeats it at Escape.
    pub(super) fn begin_replace(&mut self, document: &mut Document) {
        let count = self.pending.total();
        document.history.hold();
        self.mode = VimMode::Replace;
        self.insert = Insert::new(count, false);
        self.changed();
    }

    /// A key typed in Replace mode.
    #[optimize(size)]
    pub(super) fn replace_key(&mut self, document: &mut Document, key: VimKey) {
        let (text, caret) = (document.text(), document.caret());
        match key {
            VimKey::Char(character) => {
                // At the line's end it adds, as Insert does.
                let end = if Cursor::new(text, caret).is_at_end() { caret } else { clusters::next(text, caret) };
                let over = text[caret..end].to_string();
                let mut typed = [0; 4];
                let typed = character.encode_utf8(&mut typed);
                if document.replace(caret, end, typed, Join::Typing) {
                    self.insert.replaced.push(&over, typed.len());
                }
            }
            VimKey::NewLine => {
                // Vim breaks the line and writes over nothing.
                if document.type_text(document.newline().as_str()) {
                    self.insert.replaced.push("", document.caret() - caret);
                }
            }
            VimKey::Backspace => self.put_back(document),
            VimKey::Delete | VimKey::Escape | VimKey::Move(_) => type_key(document, key),
        }
    }

    /// Backspace: what the last key wrote over comes back.
    #[optimize(size)]
    pub(super) fn put_back(&mut self, document: &mut Document) {
        let (text, caret) = (document.text(), document.caret());
        let Some((over, typed)) = self.insert.replaced.pop() else {
            // Before where `R` began, vim only moves back.
            if caret > 0 {
                document.put_caret(clusters::previous(text, caret));
            }
            return;
        };
        let start = caret.saturating_sub(typed);
        document.replace(start, caret, &over, Join::Erasing);
        document.put_caret(start);
    }
}
