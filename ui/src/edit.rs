//! A text file being edited: text, caret, rows and view.

mod buttons;
pub(crate) mod clusters;
mod history;
mod line;
mod moves;
mod page;
mod rows;
mod vim;
mod words;

use std::ops::Range;

use crate::model::{KeyAction, Scroll};
use crate::screens::{TextRow, row_holding};

use self::history::{Edit, History, Join};
use self::rows::Splice;

pub use self::buttons::{BUTTONS, ButtonDoes};
pub use self::history::UNDO_CAP_BYTES;
pub use self::page::LineColumn;
pub use self::vim::{Ask, JJ_WAIT_MS, Register, Vim, VimKey};
pub use self::words::{WORDS_SHOWN, words};

/// Rows kept between the caret and the page's edges.
const EDGE_ROWS: usize = 2;

/// How the page lays text out; screens know its face.
pub trait Layout: Sync {
    /// Rows the page shows at once.
    fn shown(&self) -> usize;
    /// Each row of `line` as bytes, breaks left out.
    fn wrap(&self, line: &str, row: &mut dyn FnMut(usize, usize));
    /// How wide `text` is drawn.
    fn width(&self, text: &str) -> i32;
}

/// What a new line types: the file's own line end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Newline {
    Lf,
    CrLf,
}

impl Newline {
    /// The one the first line end of `text` uses.
    pub fn of(text: &str) -> Newline {
        match text.find('\n') {
            Some(at) if text[..at].ends_with('\r') => Newline::CrLf,
            _ => Newline::Lf,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Newline::Lf => "\n",
            Newline::CrLf => "\r\n",
        }
    }
}

/// A file's text being edited, with its caret and view.
pub struct Document {
    text: String,
    /// The text never grows past this many bytes.
    most: usize,
    /// A byte of `text` on a place.
    caret: usize,
    /// Where up and down keep the caret across, until sideways.
    goal: Option<i32>,
    rows: Vec<TextRow>,
    /// The first row shown.
    first: usize,
    /// The Circle Pad's scroll, apart from the caret.
    view: Scroll,
    newline: Newline,
    is_unsaved: bool,
    layout: &'static dyn Layout,
    history: History,
}

impl Document {
    /// `text` as read, the caret at its start.
    pub fn new(mut text: String, most: usize, layout: &'static dyn Layout) -> Document {
        text.reserve_exact(most.saturating_sub(text.len()));
        let rows = rows::wrap_all(&text, layout);
        let newline = Newline::of(&text);
        let history = History::new();
        let view = Scroll::default();
        Document { text, most, caret: 0, goal: None, rows, first: 0, view, newline, is_unsaved: false, layout, history }
    }

    /// The text as it would be saved.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn newline(&self) -> Newline {
        self.newline
    }

    /// Changed since it was read or saved.
    pub fn is_unsaved(&self) -> bool {
        self.is_unsaved
    }

    /// After a save wrote the text as it is.
    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
        self.is_unsaved = false;
    }

    /// Bytes it holds: text, rows and undo history.
    pub fn held_bytes(&self) -> usize {
        self.text.capacity() + self.rows.capacity() * size_of::<TextRow>() + self.history.held_bytes()
    }

    /// Puts the caret on the place at or before `at`.
    pub fn put_caret(&mut self, at: usize) {
        self.history.end_run();
        self.caret = clusters::settle(&self.text, at);
        self.goal = None;
        self.follow();
    }

    /// Does what a key does; false when nothing changed.
    pub fn apply(&mut self, action: KeyAction) -> bool {
        let mut typed = [0; 4];
        match action {
            KeyAction::Char(character) => self.type_text(character.encode_utf8(&mut typed)),
            KeyAction::Space => self.type_text(" "),
            KeyAction::Tab => self.type_text("\t"),
            KeyAction::Enter => {
                let typed = self.type_text(self.newline.as_str());
                // Undo takes typing back a line at a time.
                self.history.end_run();
                typed
            }
            KeyAction::Backspace => self.backspace(),
            KeyAction::DeleteToEnd => self.delete_to_end(),
            KeyAction::Move(motion) => self.move_caret(motion),
            KeyAction::Undo => self.undo(),
            KeyAction::Redo => self.redo(),
            KeyAction::Shift | KeyAction::Page(_) | KeyAction::Clear | KeyAction::System => false,
        }
    }

    /// Types `typed` at the caret; refused past the cap.
    pub fn type_text(&mut self, typed: &str) -> bool {
        self.replace(self.caret, self.caret, typed, Join::Typing)
    }

    /// Deletes what stands before the caret.
    pub fn backspace(&mut self) -> bool {
        let before = clusters::previous(&self.text, self.caret);
        self.replace(before, self.caret, "", Join::Erasing)
    }

    /// Deletes to the line's end; there, joins the next line.
    pub fn delete_to_end(&mut self) -> bool {
        let end = rows::line_end(&self.text, self.caret);
        let end = if end > self.caret { end } else { clusters::next(&self.text, self.caret) };
        self.replace(self.caret, end, "", Join::Alone)
    }

    /// Puts `word` over the caret's word, or types it.
    pub fn put_word(&mut self, word: &str) -> bool {
        let (start, end) = words::around(&self.text, self.caret);
        self.replace(start, end, word, Join::Alone)
    }

    /// Replaces bytes `start..end` with `with`; the caret after it.
    fn replace(&mut self, start: usize, end: usize, with: &str, join: Join) -> bool {
        let grown = self.text.len() - (end - start) + with.len();
        if (start == end && with.is_empty()) || grown > self.most {
            return false;
        }
        let edit = Edit { at: start, removed: self.text[start..end].to_string(), added: with.to_string() };
        splice(&mut self.text, &mut self.rows, self.layout, start..end, with);
        let (before, after) = (self.caret, start + with.len());
        let settled = clusters::settle(&self.text, after);
        // Typed before a mark, the caret goes past it.
        self.caret = if settled == after { after } else { clusters::next(&self.text, settled) };
        self.history.record(edit, before, self.caret, join);
        self.is_unsaved = true;
        self.goal = None;
        self.follow();
        true
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Takes back the last step; false when none is left.
    pub fn undo(&mut self) -> bool {
        self.undo_step().is_some()
    }

    /// Does again the last step undone; false when none is.
    pub fn redo(&mut self) -> bool {
        self.redo_step().is_some()
    }

    /// Undoes a step; the caret goes where it was.
    fn undo_step(&mut self) -> Option<Restored> {
        let Document { text, rows, layout, history, .. } = self;
        let step = history.undo()?;
        for edit in step.edits.iter().rev() {
            splice(text, rows, *layout, edit.at..edit.at + edit.added.len(), &edit.removed);
        }
        let ends = step.edits.iter().map(|edit| edit.at + edit.removed.len());
        let restored = Restored::of(text, step.before, step.edits.iter().map(|edit| edit.at).min(), ends.max());
        let caret = step.before;
        self.settle_after_history(caret);
        Some(restored)
    }

    /// Redoes a step; the caret goes where it ended.
    fn redo_step(&mut self) -> Option<Restored> {
        let Document { text, rows, layout, history, .. } = self;
        let step = history.redo()?;
        let before = Restored::of(text, step.before, None, None);
        for edit in &step.edits {
            splice(text, rows, *layout, edit.at..edit.at + edit.removed.len(), &edit.added);
        }
        let ends = step.edits.iter().map(|edit| edit.at + edit.added.len());
        let first = step.edits.iter().map(|edit| edit.at).min().unwrap_or_default();
        let restored = Restored { first, last: ends.max().unwrap_or(first), ..before };
        let caret = step.after;
        self.settle_after_history(caret);
        Some(restored)
    }

    /// Ends a held step; if empty, saved may return.
    fn release_step(&mut self) {
        if self.history.release() {
            self.is_unsaved = !self.history.is_saved();
        }
    }

    fn settle_after_history(&mut self, caret: usize) {
        self.caret = clusters::settle(&self.text, caret);
        self.is_unsaved = !self.history.is_saved();
        self.goal = None;
        self.follow();
    }

    /// The row the caret stands on.
    fn caret_row(&self) -> usize {
        row_holding(&self.rows, self.caret as u32)
    }

    /// Scrolls so the caret's row stays off the page's edges.
    fn follow(&mut self) {
        let shown = self.layout.shown();
        let row = self.caret_row();
        let last_first = self.rows.len().saturating_sub(shown);
        let lowest = (row + EDGE_ROWS + 1).saturating_sub(shown);
        self.first = self.first.clamp(lowest, row.saturating_sub(EDGE_ROWS).max(lowest)).min(last_first);
    }

    /// The words the strip offers at the caret.
    pub fn word_strip(&self) -> Vec<String> {
        words(&self.text, self.caret)
    }
}

/// Where an undo or a redo changed the text.
struct Restored {
    /// The caret before the step: line from nought, byte column.
    line: usize,
    column: usize,
    /// The changed bytes in the text as it is now.
    first: usize,
    last: usize,
}

impl Restored {
    fn of(text: &str, before: usize, first: Option<usize>, last: Option<usize>) -> Restored {
        let before = before.min(text.len());
        let line = text[..before].matches('\n').count();
        let column = before - rows::line_start(text, before);
        let first = first.unwrap_or_default();
        Restored { line, column, first, last: last.unwrap_or(first) }
    }
}

/// Puts `with` over the bytes `range`, then rewraps.
fn splice(text: &mut String, rows: &mut Vec<TextRow>, layout: &dyn Layout, range: Range<usize>, with: &str) {
    let splice = Splice { at: range.start, removed: range.len(), added: with.len() };
    text.replace_range(range, with);
    rows::rewrap(rows, text, splice, layout);
}

#[cfg(test)]
mod tests;
