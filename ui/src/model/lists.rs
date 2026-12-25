//! Titles and their tickets: lists above, controls below.

use super::{Binding, List, TitleDetail, TitleLine, Tone};

/// A control button on the touch screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Action {
    pub binding: Binding,
    /// Drawn in the accent colour.
    pub is_primary: bool,
    pub is_enabled: bool,
}

/// Which titles the list shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TitleFilter {
    #[default]
    All,
    /// 3DS games.
    Games,
    DsGames,
    GbaGames,
    /// Older systems' game files.
    RetroGames,
    System,
    Homebrew,
}

impl TitleFilter {
    pub const ALL: [TitleFilter; 7] = [
        TitleFilter::All,
        TitleFilter::Games,
        TitleFilter::DsGames,
        TitleFilter::GbaGames,
        TitleFilter::RetroGames,
        TitleFilter::System,
        TitleFilter::Homebrew,
    ];

    /// Its place in `ALL`.
    pub fn index(self) -> usize {
        TitleFilter::ALL.iter().position(|filter| *filter == self).unwrap_or_default()
    }
}

/// What the open menu on the touch screen acts on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Focus {
    #[default]
    None,
    /// The selected row, or the marked rows.
    Item,
    /// The whole list.
    List,
}

/// The titles on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct TitleList {
    /// The size of the titles listed, or what is missing.
    pub summary: String,
    /// Shown in place of an empty list.
    pub empty: String,
    pub filter: TitleFilter,
    /// How far the filter pills slid, in pixels.
    pub shift: i32,
    pub focus: Focus,
    /// The search narrowing the list; empty without one.
    pub search: String,
    /// Titles each filter shows, as `TitleFilter::ALL` lists them.
    pub counts: [usize; TitleFilter::ALL.len()],
    /// Section lines count as rows.
    pub rows: List<TitleLine>,
}

/// The selected title and its controls.
#[derive(Clone, PartialEq, Debug)]
pub struct TitlePanel {
    /// None when the list is empty.
    pub item: Option<TitleDetail>,
    /// Such as "6 of 45", within its section.
    pub position: String,
    /// The filter lit among the chips.
    pub filter: TitleFilter,
    /// How far the chips slid, in pixels.
    pub shift: i32,
    /// Up to three, after Up and Down.
    pub actions: Vec<Action>,
    /// Whether a search narrows the list: its control clears it.
    pub is_searched: bool,
}

/// How much of one part of a title is installed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// Nothing to show.
    Absent,
    Whole,
    /// Some of it is not installed.
    Partial,
    /// Expected, and not installed.
    Missing,
}

/// Which part of a title: game, update or DLC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Game,
    Update,
    Dlc,
}

/// A title's tickets on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct TicketList {
    /// The title's name, after Titles in the strip.
    pub title: String,
    /// Such as "3 tickets".
    pub summary: String,
    /// Shown in place of an empty list.
    pub empty: String,
    pub rows: List<TicketRow>,
}

/// One ticket in the list.
#[derive(Clone, PartialEq, Debug)]
pub struct TicketRow {
    pub slot: Slot,
    /// The part's state, as in the title's row.
    pub part: Part,
    /// Such as "Base".
    pub name: String,
    /// Its whole ticket ID, such as "0004A1B2C3D4E5F6".
    pub id: String,
    /// Whether it is this console's, such as "Matches".
    pub console: String,
    pub tone: Tone,
}

/// A ticket's part, as its letter and colour show it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TicketPart {
    pub slot: Slot,
    pub part: Part,
}

/// One fact on the ticket's card.
#[derive(Clone, PartialEq, Debug)]
pub struct TicketFact {
    pub label: String,
    pub value: String,
    /// A word after the value, such as "Matches"; often empty.
    pub verdict: String,
    pub tone: Tone,
}

/// The selected ticket and its controls.
#[derive(Clone, PartialEq, Debug)]
pub struct TicketPanel {
    /// The title's name.
    pub name: String,
    /// The ticket's part letter and state, after the name.
    pub part: Option<TicketPart>,
    /// Such as "1 of 3"; empty without tickets.
    pub position: String,
    /// The wide column: IDs, console, account, launch limit.
    pub left: Vec<TicketFact>,
    /// Issued for, size, issuer, covers.
    pub right: Vec<TicketFact>,
}
