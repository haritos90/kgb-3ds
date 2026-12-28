//! The reader: notes, text or log down both screens.

mod scroll;

use super::{List, Tone};

pub use scroll::{STICK_REST, Scroll, ScrollPace, Steer};

/// A row of the reader, one pitch high.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ReaderRow {
    /// Room before a heading.
    Gap,
    /// What brought the notes, such as "Updated to 0.30.0".
    Title(String),
    /// Under the title, such as "0.29.15 → 0.30.0".
    Change(String),
    /// A muted note, such as a truncation.
    Aside(String),
    /// The version the notes below belong to.
    Version(String),
    /// A note's first row, after its dot.
    First(String),
    /// A note's wrapped rows.
    More(String),
    /// A row of a text file, without a dot.
    Line(String),
    /// A log line's row: the first shows its time.
    Logged { time: String, text: String, tone: Tone },
}

/// One version's notes, before they are laid out.
#[derive(Clone, Copy, Debug)]
pub struct Release<'a> {
    pub version: &'a str,
    pub notes: &'a [&'a str],
}

/// How large the reader draws text: three sizes either side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReaderSize {
    Smallest,
    Smaller,
    Small,
    #[default]
    Medium,
    Large,
    Larger,
    Largest,
}

impl ReaderSize {
    pub const ALL: [ReaderSize; 7] = [
        ReaderSize::Smallest,
        ReaderSize::Smaller,
        ReaderSize::Small,
        ReaderSize::Medium,
        ReaderSize::Large,
        ReaderSize::Larger,
        ReaderSize::Largest,
    ];

    /// `by` sizes larger, or smaller when negative, held within them.
    pub fn step(self, by: i32) -> ReaderSize {
        let at = Self::ALL.iter().position(|size| *size == self).unwrap_or_default() as i32;
        Self::ALL[(at + by).clamp(0, Self::ALL.len() as i32 - 1) as usize]
    }
}

/// The rows one screen shows of the column.
#[derive(Clone, PartialEq, Debug)]
pub struct ReaderView {
    /// The rows this screen touches; `first` counts from the top.
    pub rows: List<ReaderRow>,
    /// Pixels the whole column has scrolled.
    pub offset: i32,
    /// Rows gone from the column's top since it opened.
    pub base: usize,
    /// The size the rows were laid out in.
    pub size: ReaderSize,
}
