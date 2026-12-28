//! How each section was left, kept across starts.

use server::catalog::Genre;
use server::games::GameType;
use server::store::catalog::{StorePlatform, StoreSort};
use server::store::sources::identity::StoreId;
use server::store::{Filter, Section, Sort, SortKey};
use server::views::{self, Line, direction, line_of};

use super::added::first_sort;
use super::games::Games;
use super::homebrew::Homebrew;
use super::{State, platforms};

/// The tab's own line; the others are a section's.
const TAB: &str = "store";
const HOMEBREW: &str = "homebrew";
const GAMES: &str = "games";
/// The order that Play later keeps of its own.
const LATER: &str = "later";
/// Multi-platform Store state.
const RETRO: &str = "retro";

const SECTION: &str = "section";
const PLATFORM: &str = "platform";
const FILTER: &str = "filter";
const SORT: &str = "sort";
const ORDER: &str = "order";
const CATEGORY: &str = "category";
const KIND: &str = "kind";
const GENRE: &str = "genre";
const COPIES: &str = "copies";
const ALL_COPIES: &str = "all";
const ONE_COPY: &str = "one";

fn filter(line: Line, section: Section) -> Filter {
    line.word(FILTER).and_then(|key| Filter::of_key(section, key)).unwrap_or_default()
}

/// The order `line` keeps, if `filter` offers it.
fn sort(line: Line, section: Section, filter: Filter) -> Option<Sort> {
    let key = line.word(SORT).and_then(|key| SortKey::of_key(section, filter, key))?;
    Some(Sort { key, is_descending: line.is_descending(ORDER) })
}

fn sort_words(sort: Sort) -> [(&'static str, &'static str); 2] {
    [(SORT, sort.key.key()), (ORDER, direction(sort.is_descending))]
}

impl Homebrew {
    /// The apps as `line` left them, else ordered by `first`.
    fn viewed(line: Line, first: Sort) -> Homebrew {
        let mut apps = Homebrew::sorted(sort(line, Section::Homebrew, Filter::All).unwrap_or(first));
        apps.chosen.filter = filter(line, Section::Homebrew);
        apps.category = line.word(CATEGORY).map(String::from);
        apps
    }

    fn tell_view(&self, views: &mut String, list: &str) {
        let [key, order] = sort_words(self.sort);
        let category = self.category.as_deref().unwrap_or_default();
        views::push(views, list, &[(FILTER, self.chosen.filter.key()), key, order, (CATEGORY, category)]);
    }
}

impl Games {
    fn view_as(&mut self, line: Line, later: Line) {
        self.chosen.filter = filter(line, Section::Games);
        self.sort = sort(line, Section::Games, Filter::All).unwrap_or(self.sort);
        self.later_sort = sort(later, Section::Games, Filter::PlayLater).unwrap_or(self.later_sort);
        self.kind = line.word(KIND).and_then(GameType::of_key);
        self.genre = line.word(GENRE).and_then(Genre::of_key);
        self.is_one_per_game = line.word(COPIES).map_or(self.is_one_per_game, |copies| copies != ALL_COPIES);
    }

    fn tell_view(&self, views: &mut String) {
        let [key, order] = sort_words(self.sort);
        let words = [
            (FILTER, self.chosen.filter.key()),
            key,
            order,
            (KIND, self.kind.map_or("", GameType::key)),
            (GENRE, self.genre.map_or("", Genre::key)),
            (COPIES, if self.is_one_per_game { ONE_COPY } else { ALL_COPIES }),
        ];
        views::push(views, GAMES, &words);
        views::push(views, LATER, &sort_words(self.later_sort));
    }
}

impl State {
    /// The tab as `views` left it.
    pub fn viewed(views: &str) -> Box<State> {
        let mut state = State::new();
        state.homebrew = Homebrew::viewed(line_of(views, HOMEBREW), state.homebrew.sort);
        state.games.view_as(line_of(views, GAMES), line_of(views, LATER));
        let retro = line_of(views, RETRO);
        if let Some(platform) = retro.word(PLATFORM).and_then(platforms::from_key) {
            state.set_platform(platform);
        }
        if let Some(sort) = retro.word(SORT).and_then(StoreSort::from_key) {
            state.retro.sort = sort;
        }
        let added = |line: Line| Some((StoreId::parse(line.list())?, Homebrew::viewed(line, first_sort())));
        state.added.left = views::lines(views).filter_map(added).collect();
        let open = line_of(views, TAB).word(SECTION).unwrap_or_default();
        state.added.awaited = StoreId::parse(open);
        state
    }

    /// Adds a line for the tab and each section.
    pub fn tell_views(&self, views: &mut String) {
        let store = self.added.id().or(self.added.awaited).map(|id| id.to_string());
        views::push(views, TAB, &[(SECTION, store.as_deref().unwrap_or(HOMEBREW))]);
        self.homebrew.tell_view(views, HOMEBREW);
        self.games.tell_view(views);
        if self.retro.platform() != StorePlatform::ThreeDs || self.retro.sort != StoreSort::Popular {
            views::push(views, RETRO, &[(PLATFORM, self.retro.platform().key()), (SORT, self.retro.sort.key())]);
        }
        let open = self.added.id().zip(self.added.list());
        for (id, apps) in open.into_iter().chain(self.added.left.iter().map(|(id, apps)| (*id, apps))) {
            apps.tell_view(views, &id.to_string());
        }
    }
}
