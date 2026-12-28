//! The pages of the Titles tab on the touch screen.

use super::RowCursor;

/// Where a page opened two ways goes back to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Panel,
    Menu,
}

/// What the touch screen shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    /// The selected title's card.
    Panel,
    /// Its actions, opened with A.
    Menu,
    /// Per-game Launch as vertical picker.
    LaunchAs,
    /// 300-title HOME Menu full warning notice.
    LaunchAsLimit,
    /// Its tickets, listed on the top screen.
    Tickets,
    /// The list's order, opened with Y.
    View { at: RowCursor, from: Origin },
    /// All that is known of the row, opened with X.
    Properties { from: Origin },
    /// A game's save data, from the menu.
    SaveData,
    /// Its backups, to restore one.
    Backups,
}

impl Page {
    /// The page once the row it belongs to is gone.
    pub(super) fn without_row(self) -> Page {
        match self {
            Page::View { at, .. } => Page::View { at, from: Origin::Panel },
            _ => Page::Panel,
        }
    }
}

impl Origin {
    pub(super) fn page(self) -> Page {
        match self {
            Origin::Panel => Page::Panel,
            Origin::Menu => Page::Menu,
        }
    }
}
