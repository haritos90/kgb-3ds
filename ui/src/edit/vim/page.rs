//! The page as the vim mode shows it, selection included.

use std::ops::Range;

use super::super::Document;
use super::Vim;
use crate::model::{Band, EditorPage, VimPage};

impl Vim {
    /// The page as drawn, under `folders` and `name`.
    pub fn page(&self, document: &Document, folders: String, name: String) -> EditorPage {
        let mut page = document.page(folders, name);
        let (pending, line, note) = (self.pending(), self.command_line(), self.note());
        page.vim = Some(VimPage { mode: self.mode, pending, line, note });
        if let Some(selected) = self.selected(document) {
            let shown = document.rows.iter().skip(document.first());
            for (row, place) in page.rows.rows.iter_mut().zip(shown) {
                row.band = band(document.text(), place.start as usize..place.end as usize, &selected);
            }
        }
        page
    }
}

/// The part of the row at `row` that `selected` covers.
fn band(text: &str, row: Range<usize>, selected: &Range<usize>) -> Option<Band> {
    let after = &text[row.end..];
    let is_line_end = after.starts_with('\n') || after.starts_with("\r\n");
    let takes_line_end = is_line_end && selected.end > row.end && selected.start <= row.end;
    let (start, end) = (selected.start.max(row.start), selected.end.min(row.end));
    (start < end || takes_line_end).then(|| {
        let start = start.min(row.end) - row.start;
        Band { start, end: end.max(row.start + start) - row.start, takes_line_end }
    })
}
