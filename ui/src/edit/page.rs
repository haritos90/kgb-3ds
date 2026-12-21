//! The page drawn from a document: rows shown, caret, strip.

use std::time::Instant;

use super::{Document, clusters, rows};
use crate::model::{Caret, EditorPage, EditorRow, List, ScrollPace, Steer, Window};

/// Where the caret stands, both from one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineColumn {
    pub line: usize,
    /// Characters as drawn, a tab counting one.
    pub column: usize,
}

fn line_ends(text: &str) -> usize {
    text.bytes().filter(|byte| *byte == b'\n').count()
}

impl Document {
    /// The caret's line and column.
    pub fn line_column(&self) -> LineColumn {
        let start = rows::line_start(&self.text, self.caret);
        let places = std::iter::successors(Some(start), |at| {
            let next = clusters::next(&self.text, *at);
            (next > *at && next <= self.caret).then_some(next)
        });
        LineColumn { line: line_ends(&self.text[..self.caret]) + 1, column: places.count() }
    }

    /// The first row shown.
    pub fn first(&self) -> usize {
        self.first
    }

    /// The page as drawn, under `folders` and `name`.
    pub fn page(&self, folders: String, name: String) -> EditorPage {
        let spot = self.line_column();
        let shown = self.first..(self.first + self.layout.shown()).min(self.rows.len());
        let mut line = line_ends(&self.text[..self.rows[self.first].start as usize]);
        let mut previous = None;
        let rows = self.rows[shown.clone()].iter().map(|row| {
            let (start, end) = (row.start as usize, row.end as usize);
            let begins = start == 0 || self.text.as_bytes()[start - 1] == b'\n';
            line += line_ends(&self.text[previous.unwrap_or(start)..start]) + usize::from(previous.is_none());
            previous = Some(start);
            let number = begins.then_some(line);
            EditorRow { number, text: self.text[start..end].to_string(), is_current: line == spot.line, band: None }
        });
        let rows = List { rows: rows.collect(), cursor: None, first: self.first, total: self.rows.len() };
        let caret_row = self.caret_row();
        let at = self.caret - self.rows[caret_row].start as usize;
        // The Circle Pad may have scrolled it out of view.
        let caret = shown.contains(&caret_row).then(|| Caret { row: caret_row - self.first, at });
        EditorPage {
            folders,
            name,
            is_unsaved: self.is_unsaved,
            line: spot.line,
            column: spot.column,
            rows,
            caret,
            vim: None,
        }
    }
    /// The Circle Pad scrolls whole rows; the caret stays put.
    pub fn steer(&mut self, stick: i16, window: Window, (pace, now): (&ScrollPace, Instant)) -> bool {
        let row = |offset: i32| ((offset + window.pitch / 2) / window.pitch) as usize;
        // A caret move since may have moved the view.
        if row(self.view.offset()) != self.first {
            self.view.set(self.first as i32 * window.pitch);
        }
        let steer = Steer { stick, ..Steer::default() };
        self.view.follow(&steer, (window, self.rows.len()), pace, now);
        let first = row(self.view.offset());
        let is_moved = first != self.first;
        self.first = first;
        is_moved
    }
}
