//! Touch-screen lists of rows, and what a row opens.

use super::{Command, List, Picker, Tone};

#[derive(Clone, PartialEq, Debug)]
pub struct Menu {
    pub title: String,
    pub note: String,
    /// Shows the B back button in the header.
    pub has_back: bool,
    pub rows: List<MenuRow>,
    /// Pixels of the first listed row scrolled out of view.
    pub shift: i32,
    /// Up to three buttons under the rows; four rows remain.
    pub actions: Vec<Command>,
    /// A small header button, replacing the note.
    pub header: Option<Command>,
    /// A row's values over the page, while open.
    pub picker: Option<Picker>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct MenuRow {
    pub name: String,
    pub value: String,
    /// Quiet words after the name, replacing a switch's default.
    pub note: String,
    pub tone: Tone,
    pub opens: Opens,
    /// False dims the row; it answers nothing.
    pub is_enabled: bool,
}

impl MenuRow {
    /// A group's name over its rows; taps pass it by.
    pub fn heading(name: String, value: String) -> MenuRow {
        MenuRow { name, value, note: String::new(), tone: Tone::Heading, opens: Opens::Nothing, is_enabled: false }
    }
}

/// What choosing a row does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opens {
    Nothing,
    /// Another page, marked by a chevron.
    Page,
    /// Chosen for the page before; true for the one used.
    Value(bool),
    /// The row's values; when selected, its value is a pill.
    List,
    /// Flips in place; drawn as a switch.
    Switch(Switch),
    /// A folder chosen elsewhere; its value is a path.
    Folder,
}

/// An on and off control, drawn as a switch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Switch {
    pub is_on: bool,
    /// Named after the label; none for view columns.
    pub default: Option<bool>,
}
