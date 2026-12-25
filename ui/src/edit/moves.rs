//! Where each move key takes the caret.

use super::{Document, clusters, rows};
use crate::model::CaretMove;

impl Document {
    /// Moves the caret; false when it stays.
    pub fn move_caret(&mut self, motion: CaretMove) -> bool {
        self.history.end_run();
        let shown = self.layout.shown() as isize;
        let before = self.caret;
        let text = &self.text;
        match motion {
            CaretMove::Up => return self.by_rows(-1),
            CaretMove::Down => return self.by_rows(1),
            CaretMove::PageUp => return self.by_rows(-shown),
            CaretMove::PageDown => return self.by_rows(shown),
            CaretMove::Left => self.caret = clusters::previous(text, self.caret),
            CaretMove::Right => self.caret = clusters::next(text, self.caret),
            CaretMove::WordLeft => self.caret = word_left(text, self.caret),
            CaretMove::WordRight => self.caret = word_right(text, self.caret),
            CaretMove::LineStart => self.caret = rows::line_start(text, self.caret),
            CaretMove::LineEnd => self.caret = rows::line_end(text, self.caret),
            CaretMove::FileStart => self.caret = 0,
            CaretMove::FileEnd => self.caret = text.len(),
        }
        self.goal = None;
        self.follow();
        self.caret != before
    }

    /// The caret's place across its row, in pixels.
    fn across(&self) -> i32 {
        let start = self.rows[self.caret_row()].start as usize;
        self.layout.width(&self.text[start..self.caret])
    }

    /// Moves `by` rows, holding its place across; else an end.
    fn by_rows(&mut self, by: isize) -> bool {
        let before = self.caret;
        let goal = self.goal.unwrap_or_else(|| self.across());
        let (row, last) = (self.caret_row(), self.rows.len() - 1);
        self.caret = match () {
            () if by < 0 && row == 0 => 0,
            () if by > 0 && row == last => self.text.len(),
            () => self.nearest(row.saturating_add_signed(by).min(last), goal),
        };
        // A page moves the view with the caret.
        if by.unsigned_abs() > 1 {
            self.first = self.first.saturating_add_signed(by);
        }
        self.goal = Some(goal);
        self.follow();
        self.caret != before
    }

    /// The place in `row` nearest `goal` pixels across.
    fn nearest(&self, row: usize, goal: i32) -> usize {
        let start = self.rows[row].start as usize;
        let last = rows::last_place(&self.rows, row, |at| clusters::previous(&self.text, at));
        let places = std::iter::successors(Some(start), |at| {
            let next = clusters::next(&self.text, *at);
            (next > *at && next <= last).then_some(next)
        });
        let distance = |at: &usize| (self.layout.width(&self.text[start..*at]) - goal).abs();
        places.min_by_key(distance).unwrap_or(start)
    }
}

fn char_before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

/// The start of the word before `at`.
pub(super) fn word_left(text: &str, mut at: usize) -> usize {
    while char_before(text, at).is_some_and(|character| !clusters::is_word(character)) {
        at = clusters::previous(text, at);
    }
    while char_before(text, at).is_some_and(clusters::is_word) {
        at = clusters::previous(text, at);
    }
    at
}

/// The end of the word after `at`.
pub(super) fn word_right(text: &str, mut at: usize) -> usize {
    while text[at..].chars().next().is_some_and(|character| !clusters::is_word(character)) {
        at = clusters::next(text, at);
    }
    while text[at..].chars().next().is_some_and(clusters::is_word) {
        at = clusters::next(text, at);
    }
    at
}
