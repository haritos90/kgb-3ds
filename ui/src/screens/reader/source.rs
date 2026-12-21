//! What the reader reads; its place survives new sizes.

use std::time::Instant;

use super::super::pager::{TextRow, row_holding, wrapped_rows};
use super::{TEXT_WIDTH, reader_layout, reader_window};
use crate::model::{ReaderRow, ReaderSize, Scroll, ScrollPace, Steer};

/// Where a row starts: an item, a byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Anchor {
    pub item: usize,
    pub at: usize,
}

/// Rows the reader lays out at any of its sizes.
pub trait Source {
    /// Rows in all at the size laid out last.
    fn total(&self) -> usize;
    /// Where row `row` starts.
    fn anchor(&self, row: usize) -> Anchor;
    /// The row that holds `anchor`.
    fn row_of(&self, anchor: Anchor) -> usize;
    /// Wraps everything again for `size`.
    fn lay_out(&mut self, size: ReaderSize);
}

/// What a frame's input did to the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Closed,
    Moved,
    /// L or R chose this size; the place was kept.
    Resized(ReaderSize),
    Still,
}

/// A frame's keys, as the reader takes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReaderInput {
    /// B was pressed.
    pub is_back: bool,
    /// R larger, L smaller.
    pub turn: i32,
    pub steer: Steer,
}

/// Lays `source` out at `to`, its top text kept.
pub fn resize(source: &mut impl Source, scroll: &mut Scroll, (from, to): (ReaderSize, ReaderSize)) {
    let (before, after) = (reader_window(from), reader_window(to));
    let offset = scroll.offset();
    let was_at_end = offset > 0 && offset >= before.end(source.total());
    let anchor = source.anchor(before.first(offset));
    source.lay_out(to);
    // The end stays the end: the newest stays shown.
    let row = if was_at_end { source.total() } else { source.row_of(anchor) };
    scroll.set(after.clamp(i32::try_from(row).unwrap_or(i32::MAX).saturating_mul(after.pitch), source.total()));
}

/// B closes, L and R resize, the rest scrolls.
pub fn reader_input(
    source: &mut impl Source,
    (scroll, size): (&mut Scroll, &mut ReaderSize),
    input: &ReaderInput,
    (pace, now): (&ScrollPace, Instant),
) -> Outcome {
    if input.is_back {
        return Outcome::Closed;
    }
    let to = size.step(input.turn);
    if to != *size {
        resize(source, scroll, (*size, to));
        *size = to;
        return Outcome::Resized(to);
    }
    let window = reader_window(*size);
    if scroll.follow(&input.steer, (window, source.total()), pace, now) { Outcome::Moved } else { Outcome::Still }
}

/// A text's lines wrapped to the column at `size`.
pub fn reader_rows(text: &str, size: ReaderSize) -> Vec<TextRow> {
    wrapped_rows(text, reader_layout(size).text, TEXT_WIDTH)
}

/// A text in the column: rows, then a muted tail.
pub struct ReaderText<'a> {
    pub body: &'a str,
    /// From `reader_rows`.
    pub rows: &'a [TextRow],
    /// Said under the text, such as why it ends.
    pub tail: Option<String>,
}

/// Rows the tail adds: a gap, then itself.
fn tail_rows(has_tail: bool) -> usize {
    if has_tail { 2 } else { 0 }
}

impl ReaderText<'_> {
    /// Rows in all, with the tail and its gap.
    pub fn total(&self) -> usize {
        self.rows.len() + tail_rows(self.tail.is_some())
    }

    /// Row `i`, its text copied alone.
    pub fn row(&self, i: usize) -> ReaderRow {
        match (self.rows.get(i), &self.tail) {
            (Some(row), _) => ReaderRow::Line(self.body.get(row.start as usize..row.end as usize).unwrap_or("").into()),
            (None, Some(tail)) if i > self.rows.len() => ReaderRow::Aside(tail.clone()),
            (None, _) => ReaderRow::Gap,
        }
    }
}

/// A text's rows to lay out again, held with it.
pub struct TextSource<'a> {
    pub body: &'a str,
    pub rows: &'a mut Vec<TextRow>,
    pub has_tail: bool,
}

impl Source for TextSource<'_> {
    fn total(&self) -> usize {
        self.rows.len() + tail_rows(self.has_tail)
    }

    /// A byte of the text; the tail is item one.
    fn anchor(&self, row: usize) -> Anchor {
        match self.rows.get(row) {
            Some(text) => Anchor { item: 0, at: text.start as usize },
            None => Anchor { item: 1, at: row - self.rows.len() },
        }
    }

    fn row_of(&self, anchor: Anchor) -> usize {
        match anchor.item {
            0 => row_holding(self.rows, u32::try_from(anchor.at).unwrap_or(u32::MAX)),
            _ => self.rows.len() + anchor.at,
        }
    }

    fn lay_out(&mut self, size: ReaderSize) {
        *self.rows = reader_rows(self.body, size);
    }
}
