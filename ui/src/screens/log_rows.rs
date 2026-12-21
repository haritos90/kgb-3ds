//! The log as column rows, each wrapped beside its time.

use std::collections::VecDeque;

use super::pager::{TextRow, row_holding, wrapped_rows};
use super::reader::{Anchor, Source, TEXT_WIDTH, reader_bottom, reader_layout, reader_top, reader_window};
use super::writing::time_room;
use crate::lang::Language;
use crate::model::{LogLine, ReaderRow, ReaderSize, ReaderView, Scroll, Tone};

/// Past this many times the bounds, shown lines go too.
const CEILING_TIMES: usize = 2;

/// A log line in the column: time, then wrapped text.
pub struct LogEntry<'a> {
    /// Such as `14:21:48`.
    pub time: &'a str,
    pub text: &'a str,
    pub tone: Tone,
}

impl LogEntry<'_> {
    /// Its rows at `size`: text ranges beside the time.
    pub fn rows(&self, size: ReaderSize) -> Vec<TextRow> {
        wrapped_rows(self.text, reader_layout(size).text, TEXT_WIDTH - time_room())
    }

    /// Row `index` of `rows`; only the first shows the time.
    pub fn row(&self, rows: &[TextRow], index: usize) -> ReaderRow {
        let text = rows.get(index).and_then(|row| self.text.get(row.start as usize..row.end as usize)).unwrap_or("");
        let time = if index == 0 { self.time.to_string() } else { String::new() };
        ReaderRow::Logged { time, text: text.into(), tone: self.tone }
    }
}

/// How much of the log the column keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LogBounds {
    pub lines: usize,
    /// Of text, times included.
    pub bytes: usize,
}

/// A line kept for the column, its text filled once.
struct Kept {
    time: String,
    text: String,
    tone: Tone,
}

impl Kept {
    fn entry(&self) -> LogEntry<'_> {
        LogEntry { time: &self.time, text: &self.text, tone: self.tone }
    }

    fn bytes(&self) -> usize {
        self.time.len() + self.text.len()
    }
}

/// The log's lines in the column, newest last.
#[derive(Default)]
pub struct LogRows {
    kept: VecDeque<Kept>,
    /// Rows through each line, from the column's top.
    ends: VecDeque<u32>,
    bytes: usize,
    /// Rows gone from the top since it opened.
    base: usize,
    size: ReaderSize,
}

/// Pixels `rows` rows take at `size`.
fn pixels(rows: u32, size: ReaderSize) -> i32 {
    i32::try_from(rows).unwrap_or(i32::MAX).saturating_mul(reader_layout(size).pitch)
}

impl LogRows {
    /// No lines yet, to be laid out at `size`.
    pub fn new(size: ReaderSize) -> LogRows {
        LogRows { size, ..LogRows::default() }
    }

    /// The first row of line `index`.
    fn starts(&self, index: usize) -> u32 {
        index.checked_sub(1).and_then(|before| self.ends.get(before)).copied().unwrap_or(0)
    }

    /// Rows `kept` takes at the size laid out.
    fn rows_of(&self, kept: &Kept) -> u32 {
        u32::try_from(kept.entry().rows(self.size).len()).unwrap_or(1).max(1)
    }

    /// Rows in all.
    pub fn total(&self) -> usize {
        self.ends.back().map_or(0, |end| *end as usize)
    }

    /// Adds `line` at the end, its text in `language`.
    pub fn push(&mut self, line: &LogLine, language: Language) {
        let kept = Kept { time: line.time.clone(), text: line.text(language), tone: line.tone };
        let rows = self.rows_of(&kept);
        self.bytes += kept.bytes();
        self.ends.push_back(self.ends.back().copied().unwrap_or(0) + rows);
        self.kept.push_back(kept);
    }

    /// The first row of the line `back` before the newest.
    pub fn row_from_end(&self, back: usize) -> u32 {
        self.starts(self.kept.len().saturating_sub(back))
    }

    /// How many lines before the newest `row`'s line stands.
    pub fn from_end(&self, row: usize) -> usize {
        let row = u32::try_from(row).unwrap_or(u32::MAX);
        self.kept.len().saturating_sub(self.ends.partition_point(|end| *end <= row))
    }

    fn is_over(&self, bounds: LogBounds, times: usize) -> bool {
        self.kept.len() > bounds.lines * times || self.bytes > bounds.bytes * times
    }

    /// Over `bounds`, the oldest go once above the view.
    pub fn trim(&mut self, scroll: &mut Scroll, bounds: LogBounds) -> bool {
        let top = u32::try_from(reader_window(self.size).first(scroll.offset())).unwrap_or(u32::MAX);
        let mut gone = 0;
        while self.kept.len() > 1 && self.is_over(bounds, 1) {
            let is_above = self.ends.front().is_some_and(|end| *end <= top);
            if !is_above && !self.is_over(bounds, CEILING_TIMES) {
                break;
            }
            let Some(oldest) = self.kept.pop_front() else { break };
            self.bytes -= oldest.bytes();
            gone = self.ends.pop_front().unwrap_or(gone);
        }
        if gone > 0 {
            // The view keeps its text; rows count from the top.
            self.ends.iter_mut().for_each(|end| *end -= gone);
            scroll.rebase(pixels(gone, self.size));
            self.base += gone as usize;
        }
        gone > 0
    }

    /// Row `i`, wrapped as it is asked for.
    pub fn row(&self, i: usize) -> ReaderRow {
        let row = u32::try_from(i).unwrap_or(u32::MAX);
        let index = self.ends.partition_point(|end| *end <= row);
        let Some(kept) = self.kept.get(index) else { return ReaderRow::Gap };
        let entry = kept.entry();
        entry.row(&entry.rows(self.size), (row - self.starts(index)) as usize)
    }

    /// Both screens' parts at `offset` pixels.
    pub fn views(&self, offset: i32) -> (ReaderView, ReaderView) {
        let (total, size) = (self.total(), self.size);
        let (mut above, mut below) =
            (reader_top(total, offset, size, |i| self.row(i)), reader_bottom(total, offset, size, |i| self.row(i)));
        (above.base, below.base) = (self.base, self.base);
        (above, below)
    }
}

impl Source for LogRows {
    fn total(&self) -> usize {
        LogRows::total(self)
    }

    /// The line, and the byte its row starts at.
    fn anchor(&self, row: usize) -> Anchor {
        let row = u32::try_from(row).unwrap_or(u32::MAX);
        let item = self.ends.partition_point(|end| *end <= row).min(self.kept.len().saturating_sub(1));
        let Some(kept) = self.kept.get(item) else { return Anchor::default() };
        let offset = row.saturating_sub(self.starts(item)) as usize;
        let at = kept.entry().rows(self.size).get(offset).map_or(0, |part| part.start as usize);
        Anchor { item, at }
    }

    fn row_of(&self, anchor: Anchor) -> usize {
        let Some(kept) = self.kept.get(anchor.item) else { return self.total() };
        let within = row_holding(&kept.entry().rows(self.size), u32::try_from(anchor.at).unwrap_or(u32::MAX));
        self.starts(anchor.item) as usize + within
    }

    fn lay_out(&mut self, size: ReaderSize) {
        self.size = size;
        let rows: Vec<u32> = self.kept.iter().map(|kept| self.rows_of(kept)).collect();
        let mut end = 0;
        self.ends = rows
            .into_iter()
            .map(|rows| {
                end += rows;
                end
            })
            .collect();
    }
}
