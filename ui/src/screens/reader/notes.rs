//! Release notes as paragraphs, laid out at any size.

use super::super::pager::wrap;
use super::source::{Anchor, Source};
use super::{NOTE_INDENT, TEXT_WIDTH, reader_layout};
use crate::model::{ReaderRow, ReaderSize, Release};

/// Markdown's code mark; the notes are drawn without it.
const CODE_MARK: char = '`';

/// A paragraph of the notes, before it is wrapped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Paragraph {
    /// Room before a heading.
    Gap,
    /// What brought the notes, such as "Updated to 0.30.0".
    Title(String),
    /// Under the title, such as "0.29.15 → 0.30.0".
    Change(String),
    /// The version the notes below belong to.
    Version(String),
    /// One note, wrapped after its dot.
    Note(String),
}

/// Each version's heading and notes, a gap between versions.
pub fn paragraphs(releases: &[Release]) -> Vec<Paragraph> {
    let release = |(i, release): (usize, &Release)| {
        let gap = (i > 0).then_some(Paragraph::Gap);
        let heading = Paragraph::Version(release.version.to_string());
        let notes = release.notes.iter().map(|note| Paragraph::Note(note.replace(CODE_MARK, ""))).collect::<Vec<_>>();
        gap.into_iter().chain([heading]).chain(notes)
    };
    releases.iter().enumerate().flat_map(release).collect()
}

/// The notes at one size: rows, and where each starts.
pub struct NoteText {
    paragraphs: Vec<Paragraph>,
    rows: Vec<ReaderRow>,
    anchors: Vec<Anchor>,
    size: ReaderSize,
}

impl NoteText {
    pub fn new(paragraphs: Vec<Paragraph>, size: ReaderSize) -> NoteText {
        let mut text = NoteText { paragraphs, rows: Vec::new(), anchors: Vec::new(), size };
        text.lay_out(size);
        text
    }

    pub fn total(&self) -> usize {
        self.rows.len()
    }

    pub fn row(&self, i: usize) -> ReaderRow {
        self.rows.get(i).cloned().unwrap_or(ReaderRow::Gap)
    }
}

/// `paragraph`'s rows at `size`, each with its start.
fn rows_of(paragraph: &Paragraph, size: ReaderSize) -> Vec<(usize, ReaderRow)> {
    let whole = |row: ReaderRow| vec![(0, row)];
    match paragraph {
        Paragraph::Gap => whole(ReaderRow::Gap),
        Paragraph::Title(text) => whole(ReaderRow::Title(text.clone())),
        Paragraph::Change(text) => whole(ReaderRow::Change(text.clone())),
        Paragraph::Version(text) => whole(ReaderRow::Version(text.clone())),
        Paragraph::Note(note) => {
            let parts = wrap(note, reader_layout(size).text, TEXT_WIDTH - NOTE_INDENT).into_iter().enumerate();
            let row = |(i, (start, end)): (usize, (usize, usize))| {
                let text = note[start..end].to_string();
                (start, if i == 0 { ReaderRow::First(text) } else { ReaderRow::More(text) })
            };
            parts.map(row).collect()
        }
    }
}

impl Source for NoteText {
    fn total(&self) -> usize {
        self.rows.len()
    }

    fn anchor(&self, row: usize) -> Anchor {
        self.anchors.get(row).or(self.anchors.last()).copied().unwrap_or_default()
    }

    fn row_of(&self, anchor: Anchor) -> usize {
        self.anchors.partition_point(|placed| (placed.item, placed.at) <= (anchor.item, anchor.at)).saturating_sub(1)
    }

    fn lay_out(&mut self, size: ReaderSize) {
        self.size = size;
        let laid = self.paragraphs.iter().enumerate().flat_map(|(item, paragraph)| {
            rows_of(paragraph, size).into_iter().map(move |(at, row)| (Anchor { item, at }, row))
        });
        (self.anchors, self.rows) = laid.unzip();
    }
}
