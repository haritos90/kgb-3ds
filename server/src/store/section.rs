//! The sections, their filters and orders, and their states.

use crate::games::{Presence, TitleIds};
use crate::platform::{Media, Title};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Homebrew,
    Games,
}

impl Section {
    pub const ALL: [Section; 2] = [Section::Homebrew, Section::Games];
}

/// Which rows a section keeps, by how they stand here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Installed,
    Updates,
    New,
    /// The apps every console with homebrew needs.
    Essentials,
    NotInstalled,
    /// The games marked to play later.
    PlayLater,
}

impl Filter {
    pub const ALL: [Filter; 7] = [
        Filter::All,
        Filter::Installed,
        Filter::Updates,
        Filter::New,
        Filter::Essentials,
        Filter::NotInstalled,
        Filter::PlayLater,
    ];

    /// Those `section` offers, in order.
    pub const fn of(section: Section) -> &'static [Filter] {
        match section {
            Section::Homebrew => &[Filter::All, Filter::Installed, Filter::Updates, Filter::New, Filter::Essentials],
            Section::Games => &[Filter::All, Filter::Installed, Filter::NotInstalled, Filter::PlayLater],
        }
    }

    /// Its name in requests and answers.
    pub const fn key(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Installed => "installed",
            Filter::Updates => "updates",
            Filter::New => "new",
            Filter::Essentials => "essentials",
            Filter::NotInstalled => "not_installed",
            Filter::PlayLater => "play_later",
        }
    }

    /// The filter `section` calls `key`.
    pub fn of_key(section: Section, key: &str) -> Option<Filter> {
        Filter::of(section).iter().copied().find(|filter| filter.key() == key)
    }

    /// Whether it keeps rows by what is installed.
    pub const fn tells_installed(self) -> bool {
        !matches!(self, Filter::All | Filter::Essentials | Filter::PlayLater)
    }

    /// The table rows it keeps; others keep all.
    pub(super) fn presence(self) -> Presence {
        match self {
            Filter::Installed => Presence::Installed,
            Filter::NotInstalled => Presence::NotInstalled,
            Filter::All | Filter::Updates | Filter::New | Filter::Essentials | Filter::PlayLater => Presence::Any,
        }
    }
}

/// The rows each filter keeps under a view's other choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts([usize; Filter::ALL.len()]);

impl Counts {
    pub fn by(count: impl FnMut(Filter) -> usize) -> Counts {
        Counts(Filter::ALL.map(count))
    }

    pub fn of(self, filter: Filter) -> usize {
        self.0[filter as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Name,
    Stars,
    /// The last release first.
    Newest,
    Publisher,
    Released,
    /// When it came on Play later.
    Added,
}

impl SortKey {
    /// Those `filter` of `section` offers, its default first.
    pub const fn of(section: Section, filter: Filter) -> &'static [SortKey] {
        match (section, filter) {
            (Section::Homebrew, _) => &[SortKey::Name, SortKey::Stars, SortKey::Newest],
            (Section::Games, Filter::PlayLater) => {
                &[SortKey::Added, SortKey::Name, SortKey::Publisher, SortKey::Released]
            }
            (Section::Games, _) => &[SortKey::Name, SortKey::Publisher, SortKey::Released],
        }
    }

    /// Its name in requests.
    pub const fn key(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Stars => "stars",
            SortKey::Newest => "newest",
            SortKey::Publisher => "publisher",
            SortKey::Released => "released",
            SortKey::Added => "added",
        }
    }

    /// The key `filter` of `section` calls `key`.
    pub fn of_key(section: Section, filter: Filter, key: &str) -> Option<SortKey> {
        SortKey::of(section, filter).iter().copied().find(|sort| sort.key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub is_descending: bool,
}

impl Sort {
    /// `key` as first wanted: A to Z, newest, most.
    pub const fn by(key: SortKey) -> Sort {
        Sort { key, is_descending: !matches!(key, SortKey::Name | SortKey::Publisher) }
    }

    /// The order `filter` of `section` opens in.
    pub const fn first(section: Section, filter: Filter) -> Sort {
        Sort::by(SortKey::of(section, filter)[0])
    }
}

/// How a homebrew app stands on this console.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    #[default]
    Absent,
    /// Not installed, and new in the table.
    New,
    Installed,
    /// Installed, and the table has a newer one.
    Update,
    /// Installed, and the table has an older one.
    Ahead,
    /// The installed titles are not listed yet.
    Unknown,
}

impl Standing {
    /// Its name in answers.
    pub const fn key(self) -> &'static str {
        match self {
            Standing::Absent => "absent",
            Standing::New => "new",
            Standing::Installed | Standing::Ahead => "installed",
            Standing::Update => "update",
            Standing::Unknown => "unknown",
        }
    }
}

/// How the last check of a section's table went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    /// No check has succeeded yet.
    #[default]
    Never,
    Current,
    Checking,
    Failed,
}

impl CheckState {
    /// Its name in answers.
    pub const fn key(self) -> &'static str {
        match self {
            CheckState::Never => "never",
            CheckState::Current => "current",
            CheckState::Checking => "checking",
            CheckState::Failed => "failed",
        }
    }

    /// What to show, given whether the card holds a table.
    pub const fn with_table(self, has_table: bool) -> CheckState {
        match self {
            CheckState::Checking | CheckState::Failed => self,
            CheckState::Never | CheckState::Current if has_table => CheckState::Current,
            CheckState::Never | CheckState::Current => CheckState::Never,
        }
    }
}

/// The installed titles, the inserted game card left out.
pub fn installed(titles: &[Title]) -> TitleIds {
    TitleIds::new(titles.iter().filter(|title| title.media != Some(Media::GameCard)).map(|title| title.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_section_names_its_own_filters_and_orders() {
        for section in Section::ALL {
            let filters = Filter::of(section);
            assert_eq!(filters[0], Filter::default());
            assert!(filters.iter().all(|filter| Filter::of_key(section, filter.key()) == Some(*filter)));
            for filter in filters {
                let orders = SortKey::of(section, *filter);
                assert!(orders.iter().all(|key| SortKey::of_key(section, *filter, key.key()) == Some(*key)));
                assert_eq!(Sort::first(section, *filter).key, orders[0]);
                assert_eq!(orders.contains(&SortKey::Added), *filter == Filter::PlayLater);
            }
        }
        assert_eq!(Filter::of_key(Section::Games, "updates"), None);
        assert_eq!(Filter::of_key(Section::Homebrew, "play_later"), None);
        assert_eq!(SortKey::of_key(Section::Games, Filter::Installed, "added"), None);
        assert_eq!(SortKey::of_key(Section::Games, Filter::PlayLater, "stars"), None);
        let falling = [SortKey::Stars, SortKey::Newest, SortKey::Released, SortKey::Added];
        assert!(falling.iter().all(|key| Sort::by(*key).is_descending));
        assert!(!Sort::by(SortKey::Name).is_descending && !Sort::by(SortKey::Publisher).is_descending);
    }

    #[test]
    fn counts_answer_for_the_filter_they_were_counted_by() {
        let counts = Counts::by(|filter| filter.key().len());
        assert!(Filter::ALL.iter().all(|filter| counts.of(*filter) == filter.key().len()));
        assert_eq!(Counts::default().of(Filter::New), 0);
    }

    #[test]
    fn a_kept_table_shows_as_current_until_a_check_says_otherwise() {
        use CheckState::{Checking, Current, Failed, Never};
        let shown = |has_table| [Never, Current, Checking, Failed].map(|check| check.with_table(has_table));
        assert_eq!(shown(true), [Current, Current, Checking, Failed]);
        assert_eq!(shown(false), [Never, Never, Checking, Failed]);
    }

    #[test]
    fn an_inserted_game_card_is_not_installed() {
        let title = |id, media| Title { id, media: Some(media), ..Title::default() };
        let ids = installed(&[title(3, Media::Sd), title(5, Media::GameCard), title(7, Media::Nand)]);
        assert_eq!([3, 5, 7].map(|id| ids.contains(id)), [true, false, true]);
    }
}
