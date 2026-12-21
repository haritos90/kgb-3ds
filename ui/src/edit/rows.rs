//! The wrap table: every row of text the page shows.

use super::Layout;
use crate::screens::TextRow;

/// An edit: at byte `at`, `removed` bytes became `added`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splice {
    pub at: usize,
    pub removed: usize,
    pub added: usize,
}

/// Where the line holding byte `at` starts.
pub fn line_start(text: &str, at: usize) -> usize {
    text.as_bytes()[..at].iter().rposition(|byte| *byte == b'\n').map_or(0, |i| i + 1)
}

/// Where the line holding byte `at` breaks, else the end.
pub fn line_break(text: &str, at: usize) -> usize {
    text.as_bytes()[at..].iter().position(|byte| *byte == b'\n').map_or(text.len(), |i| at + i)
}

/// Where the line holding byte `at` ends, before its break.
pub fn line_end(text: &str, at: usize) -> usize {
    let end = line_break(text, at);
    if end < text.len() && end > 0 && text.as_bytes()[end - 1] == b'\r' { end - 1 } else { end }
}

/// Rows of the lines from `start` to the break `end`.
fn wrap_lines(text: &str, start: usize, end: usize, layout: &dyn Layout, rows: &mut Vec<TextRow>) {
    let mut at = start;
    loop {
        let stop = line_break(text, at).min(end);
        let shown = line_end(text, at).min(stop);
        let place = |from: usize, to: usize| TextRow { start: (at + from) as u32, end: (at + to) as u32 };
        layout.wrap(&text[at..shown], &mut |from, to| rows.push(place(from, to)));
        if stop >= end {
            return;
        }
        at = stop + 1;
    }
}

/// Every row of `text`.
pub fn wrap_all(text: &str, layout: &dyn Layout) -> Vec<TextRow> {
    let mut rows = Vec::new();
    wrap_lines(text, 0, text.len(), layout, &mut rows);
    rows
}

/// Rewraps the lines `splice` touched in the new `text`.
pub fn rewrap(rows: &mut Vec<TextRow>, text: &str, splice: Splice, layout: &dyn Layout) {
    let start = line_start(text, splice.at);
    let end = line_break(text, splice.at + splice.added);
    let old_end = end - splice.added + splice.removed;
    let first = rows.partition_point(|row| (row.start as usize) < start);
    let last = rows.partition_point(|row| row.start as usize <= old_end);
    let mut fresh = Vec::new();
    wrap_lines(text, start, end, layout, &mut fresh);
    let moved = |at: u32| (i64::from(at) + splice.added as i64 - splice.removed as i64) as u32;
    rows[last..].iter_mut().for_each(|row| *row = TextRow { start: moved(row.start), end: moved(row.end) });
    rows.splice(first..last, fresh);
}

/// The last place in `row`: its end, unless cut there.
pub fn last_place(rows: &[TextRow], row: usize, before: impl Fn(usize) -> usize) -> usize {
    let end = rows[row].end as usize;
    let is_cut = rows.get(row + 1).is_some_and(|next| next.start as usize == end);
    if is_cut { before(end).max(rows[row].start as usize) } else { end }
}
