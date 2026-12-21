//! Debug: the Clocks page, its readings and its sheets.

use super::{Fact, Key, Menu};

/// Labelled values in their colours, under a title.
#[derive(Clone, PartialEq, Debug)]
pub struct Readings {
    pub title: String,
    pub rows: Vec<Fact>,
}

/// The Clocks menu and a sheet.
#[derive(Clone, PartialEq, Debug)]
pub struct ClockPage {
    pub menu: Menu,
    /// Drawn over the dimmed page and tabs.
    pub sheet: Option<Sheet>,
}

/// A question or an editor over the Clocks page.
#[derive(Clone, PartialEq, Debug)]
pub struct Sheet {
    pub title: String,
    /// Edited in place, left to right.
    pub fields: Vec<SheetField>,
    /// The field the pad is on.
    pub field: usize,
    /// Label and value lines, such as a change of time.
    pub rows: Vec<Fact>,
    /// Lines of buttons, top to bottom.
    pub buttons: Vec<Vec<SheetButton>>,
}

/// One field of an editor, with its unit below.
#[derive(Clone, PartialEq, Debug)]
pub struct SheetField {
    pub value: String,
    pub unit: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct SheetButton {
    pub key: Key,
    pub label: String,
    /// Small text at the right, such as the new offset.
    pub note: String,
    pub is_primary: bool,
}

/// A tapped arrow: the field or row, and which way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Step {
    pub at: usize,
    pub by: i32,
}
