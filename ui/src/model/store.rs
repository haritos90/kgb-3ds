//! The Store tab: its sections, lists and cards.

use super::{Action, Focus, Icon, Line, List};
use crate::lang::Label;

/// One of the tab's lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum StoreSection {
    #[default]
    Homebrew,
    Games,
}

impl StoreSection {
    pub const ALL: [StoreSection; 2] = [StoreSection::Homebrew, StoreSection::Games];

    /// The section after this one, round again.
    pub fn next(self) -> StoreSection {
        match self {
            StoreSection::Homebrew => StoreSection::Games,
            StoreSection::Games => StoreSection::Homebrew,
        }
    }

    /// Its name on the strip and among the choices.
    pub fn label(self) -> Label {
        match self {
            StoreSection::Homebrew => Label::StripHomebrew,
            StoreSection::Games => Label::StripGames,
        }
    }
}

/// Which rows a section shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum StoreFilter {
    #[default]
    All,
    /// Found here, as a title or a file.
    Installed,
    /// Installed, with a newer version in the store.
    Updates,
    /// In the store since the last look.
    New,
    /// Apps every console with homebrew needs.
    Essentials,
    NotInstalled,
    /// Games marked to play one day.
    PlayLater,
}

impl StoreFilter {
    /// The filters `section` offers, in order.
    pub fn of(section: StoreSection) -> &'static [StoreFilter] {
        match section {
            StoreSection::Homebrew => &[
                StoreFilter::All,
                StoreFilter::Installed,
                StoreFilter::Updates,
                StoreFilter::New,
                StoreFilter::Essentials,
            ],
            StoreSection::Games => {
                &[StoreFilter::All, StoreFilter::Installed, StoreFilter::NotInstalled, StoreFilter::PlayLater]
            }
        }
    }

    /// What an added store offers: nothing notes its new apps.
    pub const ADDED: &'static [StoreFilter] = &[StoreFilter::All, StoreFilter::Installed, StoreFilter::Updates];

    /// Its place among the filters of `section`.
    pub fn index(self, section: StoreSection) -> usize {
        StoreFilter::of(section).iter().position(|filter| *filter == self).unwrap_or_default()
    }
}

/// Where an app or a game stands on this console.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Standing {
    /// Not installed, not new, not listed.
    #[default]
    Absent,
    /// Not installed; in the store since the last look.
    New,
    Installed,
    /// Only its files are here: its title is not installed.
    NoTitle,
    /// Installed; the files it starts are gone.
    NoFiles,
    /// Installed; the store holds a newer version.
    Update,
    /// Not installed; on the Play later list.
    Listed,
    /// On the Play later list; the table lacks its row.
    Missing,
    /// The console has not listed its titles yet.
    Unknown,
}

impl Standing {
    /// Whether a row says it in words.
    pub(crate) fn is_told(self) -> bool {
        matches!(self, Standing::NoTitle | Standing::NoFiles)
    }

    /// The words that name it.
    pub fn label(self) -> Label {
        match self {
            Standing::Absent => Label::StoreStandingAbsent,
            Standing::New => Label::StoreStandingNew,
            Standing::Installed => Label::StoreStandingInstalled,
            Standing::NoTitle => Label::StoreStandingNoTitle,
            Standing::NoFiles => Label::StoreStandingNoFiles,
            Standing::Update => Label::StoreStandingUpdate,
            Standing::Listed => Label::StoreStandingListed,
            Standing::Missing => Label::StoreStandingMissing,
            Standing::Unknown => Label::StoreStandingUnknown,
        }
    }
}

/// Where an installed app was found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Found {
    /// An installed title, by its ID.
    Title(String),
    /// A file on the card, by its path.
    File(String),
}

/// How the last look at a section's table went.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum StoreCheck {
    /// The list is as the store gave it.
    #[default]
    Current,
    /// The card is being read: what it holds is unknown.
    Reading,
    /// The card does not give the list it holds.
    Unread,
    /// The filter needs the titles, which are not listed yet.
    Unlisted,
    /// No list yet, and no look begun.
    Never,
    /// Retro platform catalog is not downloaded yet.
    NotDownloaded,
    /// Network unavailable while fetching the catalog.
    Offline,
    Checking,
    /// The look failed; the list kept from before shows.
    Failed,
}

/// A section's rows on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct StoreList {
    pub section: StoreSection,
    /// Custom platform heading; empty uses `section`.
    pub title: String,
    /// The sort in use, such as "Name ↑".
    pub summary: String,
    /// The search narrowing the list; empty without one.
    pub search: String,
    pub check: StoreCheck,
    /// A type, genre or category leaves rows out.
    pub is_narrowed: bool,
    /// The section's table is on the card.
    pub has_table: bool,
    pub filter: StoreFilter,
    /// Dynamic shelf pills; empty uses `StoreFilter::of`.
    pub shelves: Vec<String>,
    /// Active shelf index when `shelves` is non-empty.
    pub shelf_at: usize,
    /// How far the filter pills slid, in pixels.
    pub shift: i32,
    pub focus: Focus,
    /// Rows by `StoreFilter::of`; empty until a reading answered.
    pub counts: Vec<usize>,
    pub rows: List<StoreRow>,
}

/// One app or game in the list.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct StoreRow {
    pub name: String,
    pub standing: Standing,
    /// The fact the sort follows, such as the author.
    pub detail: String,
    /// Whether that fact counts stars.
    pub is_starred: bool,
    /// A game's region, such as "EUR"; an app's tag.
    pub region: String,
    /// A game's tag, such as "GBA"; empty on 3DS.
    pub platform: String,
    /// An app's latest version; empty for a game.
    pub version: String,
    /// What its install does now, in place of the facts.
    pub doing: Option<Line>,
    /// As `list_icon` makes it; without pixels while read.
    pub icon: Option<Icon>,
}

/// An added store's rows, under the store's name.
#[derive(Clone, PartialEq, Debug)]
pub struct AddedList {
    pub store: String,
    /// As a list of apps, filtered by `StoreFilter::ADDED`.
    pub list: StoreList,
}

/// The selected row, as its card shows it.
#[derive(Clone, PartialEq, Debug)]
pub enum StoreItem {
    App(StoreDetail),
    Game(GameDetail),
}

impl StoreItem {
    pub fn name(&self) -> &str {
        match self {
            StoreItem::App(app) => &app.name,
            StoreItem::Game(game) => &game.name,
        }
    }
}

/// A homebrew app's card.
#[derive(Clone, PartialEq, Debug)]
pub struct StoreDetail {
    pub name: String,
    pub author: String,
    /// Empty when the store names none.
    pub licence: String,
    /// The count, such as "3,120"; empty when none is told.
    pub stars: String,
    pub categories: Vec<String>,
    /// The store's newest version.
    pub version: String,
    /// The version found here; empty when none is told.
    pub installed: String,
    /// Whether KGB's record alone tells that version.
    pub is_recorded: bool,
    /// Whether it alone tells the standing.
    pub is_standing_recorded: bool,
    /// Whether it is known to be the newest.
    pub is_newest: bool,
    /// The day of the newest version.
    pub day: String,
    pub description: String,
    pub standing: Standing,
    pub found: Option<Found>,
    /// What its install does now, in place of the standing.
    pub doing: Option<Line>,
    /// 48 by 48, or without pixels while read or missing.
    pub icon: Option<Icon>,
}

/// A game's card; what the table lacks is empty.
#[derive(Clone, PartialEq, Debug)]
pub struct GameDetail {
    pub name: String,
    pub publisher: String,
    /// Such as "3DS game" or "Virtual Console".
    pub kind: String,
    /// Such as "Game Boy Advance"; empty when untold.
    pub platform: String,
    /// The genres.
    pub tags: Vec<String>,
    /// Such as "EUR".
    pub region: String,
    /// Such as "CTR-P-ABCE".
    pub product: String,
    /// The day it was released.
    pub day: String,
    /// Codes such as "EN, FR".
    pub languages: String,
    pub standing: Standing,
    /// Shown once installed.
    pub title_id: String,
    /// The day it joined Play later, while on it.
    pub added: String,
    /// Critic rating such as "8.7"; empty when untold.
    pub rating: String,
    /// Curated collection name; empty when untold.
    pub collection: String,
}

/// The selected row and its controls.
#[derive(Clone, PartialEq, Debug)]
pub struct StorePanel {
    pub section: StoreSection,
    /// Custom platform heading when no row is selected.
    pub title: String,
    /// None in an empty list, or while unread.
    pub item: Option<StoreItem>,
    /// Such as "7 of 410"; empty in an empty list.
    pub position: String,
    /// The filter lit among the chips.
    pub filter: StoreFilter,
    /// Dynamic shelf chips; empty uses `StoreFilter::of`.
    pub shelves: Vec<String>,
    /// Active shelf index when `shelves` is non-empty.
    pub shelf_at: usize,
    /// How far the chips slid, in pixels.
    pub shift: i32,
    /// A search is on: the header offers to clear it.
    pub is_searched: bool,
    /// Up to three, after Up and Down.
    pub actions: Vec<Action>,
}

/// An added store's selected row, or the store itself.
#[derive(Clone, PartialEq, Debug)]
pub struct AddedPanel {
    pub panel: StorePanel,
    /// The Homebrew app it stands beside; empty without.
    pub twin: String,
    /// Shown while no row is selected.
    pub store: AddedStore,
}

/// What is known of a store someone added.
#[derive(Clone, PartialEq, Debug)]
pub struct AddedStore {
    /// The link's file name until that file was read.
    pub name: String,
    /// Empty until its file was read.
    pub author: String,
    /// The link, without `https://`.
    pub address: String,
    pub check: StoreCheck,
    /// Such as "checked 14:05"; empty before the first answer.
    pub checked: String,
    /// Why the last look failed, and what helps.
    pub cause: String,
    pub advice: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_filter_knows_its_place() {
        for section in StoreSection::ALL {
            for (at, filter) in StoreFilter::of(section).iter().enumerate() {
                assert_eq!(filter.index(section), at, "{section:?}");
            }
        }
    }

    #[test]
    fn an_added_stores_filters_keep_their_places_among_homebrews() {
        for (at, filter) in StoreFilter::ADDED.iter().enumerate() {
            assert_eq!(filter.index(StoreSection::Homebrew), at);
        }
    }

    #[test]
    fn a_filter_the_section_lacks_reads_as_all() {
        assert_eq!(StoreFilter::Updates.index(StoreSection::Games), 0);
        assert_eq!(StoreFilter::NotInstalled.index(StoreSection::Homebrew), 0);
    }

    #[test]
    fn sections_step_in_order_and_round_again() {
        let mut section = StoreSection::default();
        for expected in StoreSection::ALL.into_iter().cycle().skip(1).take(StoreSection::ALL.len()) {
            section = section.next();
            assert_eq!(section, expected);
        }
        assert_eq!(section, StoreSection::default());
    }
}
