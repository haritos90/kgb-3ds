//! Rows on the top screen, scrolled from the touch screen.

use super::{Command, FileKind, Icon, List, Pair, Window};

/// A text file's rows on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct TextPage {
    pub rows: List<String>,
    /// Pixels of the first row above the page.
    pub shift: i32,
    /// Shown in place of an empty file.
    pub empty: String,
}

/// Facts on the top screen, scrolled in pixels.
#[derive(Clone, PartialEq, Debug)]
pub struct FactPage {
    pub rows: List<FactRow>,
    /// Pixels of the first row above the page.
    pub shift: i32,
    /// Where values start, past the page's widest label.
    pub value_left: i32,
}

/// One line of a fact page.
#[derive(Clone, PartialEq, Debug)]
pub enum FactRow {
    /// Names the facts under it.
    Heading(String),
    /// A wrapped value's later lines have an empty label.
    Fact { label: String, value: String, is_ahead: bool },
    /// A line of running text across the page.
    Line(String),
    /// A muted line under a group's facts.
    Note(String),
}

impl FactRow {
    /// A fact's label; none for a heading.
    pub fn label(&self) -> Option<&str> {
        match self {
            FactRow::Fact { label, .. } => Some(label),
            FactRow::Heading(_) | FactRow::Line(_) | FactRow::Note(_) => None,
        }
    }
}

/// Facts under one heading.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct FactGroup {
    pub heading: String,
    pub facts: Vec<Pair>,
    /// Running text under them, a paragraph each.
    pub lines: Vec<String>,
    /// Places of the facts dated after the console's clock.
    pub ahead: Vec<usize>,
    /// Said under the facts when some are ahead.
    pub note: String,
}

/// A crash dump on the top screen, scrolled in pixels.
#[derive(Clone, PartialEq, Debug)]
pub struct DumpPage {
    pub rows: List<DumpRow>,
    /// Pixels of the first row above the page.
    pub shift: i32,
    /// Shown while there are no rows.
    pub empty: String,
    /// Where fact values start, past the widest fact label.
    pub value_left: i32,
}

#[derive(Clone, PartialEq, Debug)]
pub enum DumpRow {
    Fact {
        label: String,
        value: String,
    },
    /// Words side by side, such as registers.
    Words(Vec<Word>),
}

impl DumpRow {
    /// A fact's label; none for words.
    pub fn label(&self) -> Option<&str> {
        match self {
            DumpRow::Fact { label, .. } => Some(label),
            DumpRow::Words(_) => None,
        }
    }
}

/// A named word of memory, such as a register.
#[derive(Clone, PartialEq, Debug)]
pub struct Word {
    pub name: String,
    pub value: String,
}

/// The touch screen under rows on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Pager {
    /// The header, such as "Properties".
    pub head: String,
    pub name: String,
    /// Under the name, such as the publisher.
    pub detail: String,
    /// 48 by 48; without it, the kind's icon.
    pub icon: Option<Icon>,
    pub kind: FileKind,
    /// The rows' view on the top screen.
    pub window: Window,
    /// The first row touched, rows shown and rows in all.
    pub first: usize,
    pub shown: usize,
    pub total: usize,
    /// Pixels of the first row above the page.
    pub shift: i32,
    /// A header button at the right; the range moves down.
    pub header: Option<Command>,
    /// A wide button under the card.
    pub more: Option<Command>,
}
