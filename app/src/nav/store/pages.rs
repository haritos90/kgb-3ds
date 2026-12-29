//! View, and the values its rows open.

use server::catalog::Genre;
use server::config::RegionFirst;
use server::games::GameType;
use server::store::catalog::{StorePlatform, StoreSort};
use server::store::sources::{MOST_STORES, called};
use server::store::{Filter, Sort, SortKey};
use ui::Label;
use ui::lang::capitalized;
use ui::model::{Bottom, Cell, Grid, Key, MenuRow, Opens, Place, StoreSection, Tone};
use ui::screens::MENU_WINDOW;

use super::adding::Adding;
use super::options::{menu, menu_row};
use super::{Page, State, game_card, platforms};
use crate::app::App;
use crate::language;
use crate::nav::files::view::{direction_label, switch_cell};
use crate::nav::titles::facts::genre_label;
use crate::nav::{Ask, Effect, Keys, RowCursor};

/// One row of the View page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Store,
    Platform,
    MorePlatforms,
    Shelf,
    Sort(SortKey),
    RetroSort(StoreSort),
    Direction,
    RetroDirection,
    Category,
    Kind,
    Genre,
    OnePerGame,
    RegionFirst,
}

fn sort_label(key: SortKey) -> Label {
    match key {
        SortKey::Name => Label::ViewKeyName,
        SortKey::Stars => Label::ViewKeyStars,
        SortKey::Newest => Label::ViewKeyNewest,
        SortKey::Publisher => Label::ViewKeyPublisher,
        SortKey::Released => Label::ViewKeyReleased,
        SortKey::Added => Label::ViewKeyAdded,
    }
}

/// Such as "Name ↑"; popularity in its short form.
pub(super) fn order_label(sort: Sort) -> String {
    let way = if sort.is_descending { Label::ViewOrderDescending } else { Label::ViewOrderAscending };
    let label = if sort.key == SortKey::Stars { Label::ViewShortStars } else { sort_label(sort.key) };
    language::fill(way, &[language::text(label)])
}

fn cell(label: Label, value: String) -> Cell {
    let label = language::string(label);
    Cell { label, value, is_enabled: true, is_current: false, opens_more: false, switch: None }
}

/// A row that opens its values, `value` in use.
fn opener(label: Label, value: String) -> Cell {
    Cell { opens_more: true, ..cell(label, value) }
}

fn all() -> String {
    language::string(Label::ChipAll)
}

fn region_name(region: RegionFirst) -> String {
    region.code().map_or_else(|| language::string(Label::ViewRegionConsole), str::to_string)
}

/// 0 for none, else one past its place in `values`.
fn used<T: PartialEq>(values: &[T], chosen: Option<&T>) -> usize {
    chosen.and_then(|chosen| values.iter().position(|value| value == chosen)).map_or(0, |at| at + 1)
}

/// The value at place `at`, where 0 is none.
fn picked<T: Copy>(values: &[T], at: usize) -> Option<T> {
    at.checked_sub(1).and_then(|at| values.get(at).copied())
}

/// The name of the value at `place` of row `of`.
fn value_name(of: Choice, place: usize) -> String {
    let named = |label: Option<Label>| label.map_or_else(all, language::string);
    match of {
        Choice::Kind => named(picked(&GameType::ALL, place).map(game_card::type_label)),
        Choice::Genre => named(picked(&Genre::ALL, place).map(genre_label)),
        Choice::RegionFirst => RegionFirst::ALL.get(place).map_or_default(|region| region_name(*region)),
        _ => String::new(),
    }
}

impl State {
    /// Opens the primary platform picker directly (from SELECT).
    #[optimize(size)]
    pub(super) fn open_platforms(&mut self) {
        let total = self.total_of(Choice::Platform);
        let used = self.used_of(Choice::Platform).unwrap_or(StorePlatform::PRIMARY.len());
        self.place = Place::at(used, total, MENU_WINDOW);
        self.page = Page::Values { of: Choice::Platform, at: None };
    }

    /// The rows of View for the tab and its filter.
    #[optimize(size)]
    fn choices(&self) -> Vec<Choice> {
        if self.is_retro() {
            let mut rows = vec![Choice::Platform, Choice::Shelf];
            rows.extend(platforms::RETRO_SORTS.into_iter().map(Choice::RetroSort));
            rows.push(Choice::RetroDirection);
            return rows;
        }
        let filter = self.chosen().filter;
        // An added store counts no stars.
        let is_told = |key: &&SortKey| self.added_id().is_none() || **key != SortKey::Stars;
        let sorts = SortKey::of(self.listed(), filter).iter().filter(is_told).map(|key| Choice::Sort(*key));
        let rest: &[Choice] = match (self.section, filter) {
            (StoreSection::Homebrew, _) => &[Choice::Category],
            (StoreSection::Games, Filter::PlayLater) => &[Choice::Kind, Choice::Genre],
            (StoreSection::Games, _) => &[Choice::Kind, Choice::Genre, Choice::OnePerGame, Choice::RegionFirst],
        };
        let first = if self.section == StoreSection::Homebrew { Choice::Store } else { Choice::Platform };
        [first].into_iter().chain(sorts).chain([Choice::Direction]).chain(rest.iter().copied()).collect()
    }

    /// A or a tap applies a row; B goes back.
    #[optimize(size)]
    pub(super) fn view_input(&mut self, keys: &Keys, mut at: RowCursor) {
        if keys.is_pressed(Key::B) {
            self.page = Page::Panel;
            return;
        }
        let choices = self.choices();
        let total = choices.len();
        at.step(keys.up_down, total, total);
        let tapped = keys.row.filter(|row| *row < total);
        let chosen = tapped.or(keys.is_pressed(Key::A).then_some(at.cursor()));
        if let Some(row) = chosen {
            at.jump(row, total, total);
        }
        self.page = Page::View { at };
        let Some(choice) = chosen.and_then(|row| choices.get(row).copied()) else { return };
        match choice {
            Choice::Sort(key) => {
                let sort = self.sort_mut();
                if key != sort.key {
                    *sort = Sort::by(key);
                }
            }
            Choice::Direction => {
                let sort = self.sort_mut();
                sort.is_descending = !sort.is_descending;
            }
            Choice::RetroSort(wanted) => {
                let next = match (self.retro.sort, wanted) {
                    (StoreSort::YearNewest | StoreSort::YearOldest, StoreSort::YearNewest) => self.retro.sort,
                    _ => wanted,
                };
                self.retro.sort = next;
                self.retro.rebuild();
            }
            Choice::RetroDirection => {
                let flipped = match self.retro.sort {
                    StoreSort::YearNewest => Some(StoreSort::YearOldest),
                    StoreSort::YearOldest => Some(StoreSort::YearNewest),
                    _ => None,
                };
                if let Some(next) = flipped {
                    self.retro.sort = next;
                    self.retro.rebuild();
                }
            }
            Choice::OnePerGame => self.games.is_one_per_game = !self.games.is_one_per_game,
            Choice::RegionFirst if !self.games.is_one_per_game => {}
            Choice::Store
            | Choice::Platform
            | Choice::MorePlatforms
            | Choice::Shelf
            | Choice::Category
            | Choice::Kind
            | Choice::Genre
            | Choice::RegionFirst => {
                let used = self
                    .used_of(choice)
                    .unwrap_or_else(|| if choice == Choice::Platform { StorePlatform::PRIMARY.len() } else { 0 });
                self.place = Place::at(used, self.total_of(choice), MENU_WINDOW);
                self.page = Page::Values { of: choice, at: Some(at) };
            }
        }
    }

    #[optimize(size)]
    pub(super) fn view_bottom(&self, at: RowCursor) -> Bottom {
        let sort = self.sort();
        let retro_sort = self.retro.sort;
        let games = &self.games;
        let cell = |choice: &Choice| match choice {
            Choice::Store => opener(Label::ViewStore, self.store_name()),
            Choice::Platform => opener(Label::ViewPlatform, platforms::short_name(self.retro.platform())),
            Choice::MorePlatforms => opener(Label::StoreMoreSystems, String::new()),
            Choice::Shelf => opener(Label::ViewShelf, self.retro.active_shelf_name()),
            Choice::Sort(key) => Cell { is_current: *key == sort.key, ..cell(sort_label(*key), String::new()) },
            Choice::RetroSort(key) => {
                let is_on = match (retro_sort, *key) {
                    (StoreSort::YearNewest | StoreSort::YearOldest, StoreSort::YearNewest) => true,
                    (cur, want) => cur == want,
                };
                Cell { is_current: is_on, ..cell(platforms::sort_label(*key), String::new()) }
            }
            Choice::Direction => cell(Label::ViewOrder, direction_label(sort.is_descending).to_string()),
            Choice::RetroDirection => Cell {
                is_enabled: matches!(retro_sort, StoreSort::YearNewest | StoreSort::YearOldest),
                ..cell(Label::ViewOrder, direction_label(platforms::is_descending(retro_sort)).to_string())
            },
            Choice::Category => {
                opener(Label::ViewCategory, self.apps().category.as_deref().map_or_else(all, capitalized))
            }
            Choice::Kind => opener(
                Label::ViewType,
                games.kind.map_or_else(all, |chosen| language::string(game_card::type_label(chosen))),
            ),
            Choice::Genre => {
                opener(Label::ViewGenre, games.genre.map_or_else(all, |genre| language::string(genre_label(genre))))
            }
            Choice::OnePerGame => switch_cell(Label::ViewOnePerGame, games.is_one_per_game),
            Choice::RegionFirst => Cell {
                is_enabled: games.is_one_per_game,
                ..opener(Label::ViewRegionFirst, region_name(games.region_first()))
            },
        };
        Bottom::Grid(Grid {
            title: language::string(Label::HeadView),
            note: String::new(),
            columns: 1,
            cells: self.choices().iter().map(cell).collect(),
            cursor: at.cursor(),
        })
    }

    /// A Homebrew store's name; an added store's check beside it.
    fn store_row(&self, at: usize) -> MenuRow {
        let row = |name, value: Option<Label>, tone| {
            let opens = Opens::Value(at == self.section_at());
            menu_row(name, value.map_or_default(language::string), tone, opens, true)
        };
        if at == 0 {
            return row(language::string(Label::StoreUniversalDb), None, Tone::Muted);
        }
        let sources = self.added.sources();
        let Some(source) = sources.get(at - 1) else {
            let name = language::string(Label::StoreAdd);
            return if sources.len() < MOST_STORES {
                menu_row(name, String::new(), Tone::Plain, Opens::Page, true)
            } else {
                let why = capitalized(language::text(Label::FixRemoveStore));
                menu_row(name, why, Tone::Muted, Opens::Nothing, false)
            };
        };
        let (state, tone) = match &source.fault {
            _ if self.added.is_fetching(source.id) => (Some(Label::StoreChecking), Tone::Muted),
            Some(_) => (Some(Label::StoreCheckFailed), Tone::Warn),
            None => (None, Tone::Muted),
        };
        row(called(sources, source, language::current()), state, tone)
    }

    /// How many values the row `of` offers.
    #[optimize(size)]
    fn total_of(&self, of: Choice) -> usize {
        match of {
            // The last row adds a store.
            Choice::Store => self.sections() + 1,
            // Primary platforms plus "More systems…".
            Choice::Platform => StorePlatform::PRIMARY.len() + 1,
            Choice::MorePlatforms => StorePlatform::SECONDARY.len(),
            Choice::Shelf => self.retro.shelf_names().len(),
            Choice::Category => self.apps().narrowed().categories.len() + 1,
            Choice::Kind => GameType::ALL.len() + 1,
            Choice::Genre => Genre::ALL.len() + 1,
            Choice::RegionFirst => RegionFirst::ALL.len(),
            Choice::Sort(_)
            | Choice::RetroSort(_)
            | Choice::Direction
            | Choice::RetroDirection
            | Choice::OnePerGame => 0,
        }
    }

    /// The place of the value in use, if offered.
    #[optimize(size)]
    fn used_of(&self, of: Choice) -> Option<usize> {
        match of {
            Choice::Store => Some(self.section_at()),
            Choice::Platform => StorePlatform::PRIMARY.iter().position(|plat| *plat == self.retro.platform()),
            Choice::MorePlatforms => StorePlatform::SECONDARY.iter().position(|plat| *plat == self.retro.platform()),
            Choice::Shelf => Some(self.retro.shelf_at()),
            Choice::RegionFirst => RegionFirst::ALL.iter().position(|region| *region == self.games.region_first()),
            Choice::Category => match &self.apps().category {
                None => Some(0),
                Some(chosen) => {
                    let mut names = self.apps().narrowed().categories.iter().map(|(name, _)| name);
                    names.position(|name| name == chosen).map(|at| at + 1)
                }
            },
            Choice::Kind => Some(used(&GameType::ALL, self.games.kind.as_ref())),
            Choice::Genre => Some(used(&Genre::ALL, self.games.genre.as_ref())),
            Choice::Sort(_)
            | Choice::RetroSort(_)
            | Choice::Direction
            | Choice::RetroDirection
            | Choice::OnePerGame => None,
        }
    }

    /// A or tap picks a value, returning cleanly.
    #[optimize(size)]
    pub(super) fn values_input(&mut self, app: &App, keys: &Keys, of: Choice, at: Option<RowCursor>) -> Effect {
        if keys.is_pressed(Key::B) {
            if of == Choice::MorePlatforms {
                let total = self.total_of(Choice::Platform);
                self.place = Place::at(StorePlatform::PRIMARY.len(), total, MENU_WINDOW);
                self.page = Page::Values { of: Choice::Platform, at };
            } else {
                self.page = at.map_or(Page::Panel, |at| Page::View { at });
            }
            return Effect::None;
        }
        let total = self.total_of(of);
        self.place.step(keys.up_down, total, MENU_WINDOW);
        self.place.scroll(keys.scroll, total, MENU_WINDOW);
        if let Some(row) = keys.row {
            self.place.tap(row, total, MENU_WINDOW);
        }
        if keys.row.is_none() && !keys.is_pressed(Key::A) {
            return Effect::None;
        }
        if of == Choice::Store && self.place.cursor() == self.sections() {
            // The row itself says why no more fits.
            return if app.stores.has_room() { Effect::Ask(Ask::AddStore(Adding::From)) } else { Effect::None };
        }
        if of == Choice::Platform && self.place.cursor() == StorePlatform::PRIMARY.len() {
            let used = self.used_of(Choice::MorePlatforms).unwrap_or_default();
            self.place = Place::at(used, StorePlatform::SECONDARY.len(), MENU_WINDOW);
            self.page = Page::Values { of: Choice::MorePlatforms, at };
            return Effect::None;
        }
        self.apply(app, of, self.place.cursor());
        self.page = match (of, at) {
            (Choice::Platform | Choice::MorePlatforms, Some(_)) => Page::View { at: RowCursor::default() },
            (_, Some(at)) => Page::View { at },
            (_, None) => Page::Panel,
        };
        Effect::None
    }

    /// Takes the value at `place` of row `of`.
    #[optimize(size)]
    fn apply(&mut self, app: &App, of: Choice, place: usize) {
        match of {
            Choice::Store => self.show_at(place),
            Choice::Platform => {
                if let Some(&platform) = StorePlatform::PRIMARY.get(place) {
                    self.set_platform(platform);
                }
            }
            Choice::MorePlatforms => {
                if let Some(&platform) = StorePlatform::SECONDARY.get(place) {
                    self.set_platform(platform);
                }
            }
            Choice::Shelf => self.retro.select_shelf_at(place),
            Choice::Category => {
                let categories = &self.apps().narrowed().categories;
                let chosen = place.checked_sub(1).and_then(|at| categories.get(at)).map(|(name, _)| name.clone());
                self.apps_mut().category = chosen;
            }
            Choice::Kind => self.games.kind = picked(&GameType::ALL, place),
            Choice::Genre => self.games.genre = picked(&Genre::ALL, place),
            Choice::RegionFirst => {
                if let Some(region) = RegionFirst::ALL.get(place) {
                    app.update_settings(|settings| settings.store_region = *region);
                    self.games.lead_with(*region);
                }
            }
            Choice::Sort(_)
            | Choice::RetroSort(_)
            | Choice::Direction
            | Choice::RetroDirection
            | Choice::OnePerGame => {}
        }
    }

    #[optimize(size)]
    fn platform_row(&self, list: &[StorePlatform], at: usize, is_old_3ds: bool) -> MenuRow {
        let bookmarks = self.retro.bookmarks();
        let Some(&platform) = list.get(at) else {
            let saved: usize =
                StorePlatform::SECONDARY.iter().map(|plat| bookmarks.count_for_store_platform(*plat)).sum();
            let note = if saved > 0 {
                language::fill(Label::PillPlayLater, &[&language::count(saved as u64)])
            } else {
                String::new()
            };
            return menu_row(language::string(Label::StoreMoreSystems), note, Tone::Muted, Opens::Page, true);
        };
        let saved = bookmarks.count_for_store_platform(platform);
        let new_only = is_old_3ds && platform.needs_new_3ds();
        let value = match (saved > 0, new_only) {
            (true, true) => {
                let count = language::fill(Label::PillPlayLater, &[&language::count(saved as u64)]);
                language::fill(Label::DetailPair, &[&count, language::text(Label::StoreNew3dsHint)])
            }
            (true, false) => language::fill(Label::PillPlayLater, &[&language::count(saved as u64)]),
            (false, true) => language::string(Label::StoreNew3dsHint),
            (false, false) => String::new(),
        };
        menu_row(
            platforms::short_name(platform),
            value,
            Tone::Muted,
            Opens::Value(platform == self.retro.platform()),
            true,
        )
    }

    #[optimize(size)]
    pub(super) fn values_bottom(&self, of: Choice, is_old_3ds: bool) -> Bottom {
        let (total, used) = (self.total_of(of), self.used_of(of));
        let narrowed = self.apps().narrowed();
        let shelves = if of == Choice::Shelf { self.retro.shelf_names() } else { Vec::new() };
        let category = |at: usize| {
            let (name, count) = match at.checked_sub(1).and_then(|at| narrowed.categories.get(at)) {
                Some((name, count)) => (capitalized(name), *count),
                None => (all(), narrowed.every),
            };
            let tone = if Some(at) == used { Tone::Accent } else { Tone::Muted };
            menu_row(name, language::count(count as u64), tone, Opens::Page, true)
        };
        let value =
            |at: usize| menu_row(value_name(of, at), String::new(), Tone::Muted, Opens::Value(Some(at) == used), true);
        let row = |at: usize| match of {
            Choice::Store => self.store_row(at),
            Choice::Platform => self.platform_row(&StorePlatform::PRIMARY, at, is_old_3ds),
            Choice::MorePlatforms => self.platform_row(&StorePlatform::SECONDARY, at, is_old_3ds),
            Choice::Shelf => {
                let name = shelves.get(at).cloned().unwrap_or_default();
                menu_row(name, String::new(), Tone::Muted, Opens::Value(Some(at) == used), true)
            }
            Choice::Category => category(at),
            _ => value(at),
        };
        let (title, note) = match of {
            Choice::Platform => (Label::ViewPlatform, Label::HeadView),
            Choice::MorePlatforms => (Label::StoreMoreSystems, Label::ViewPlatform),
            Choice::Shelf => (Label::ViewShelf, Label::HeadView),
            Choice::Category => (Label::ViewCategory, Label::HeadView),
            Choice::Kind => (Label::ViewType, Label::HeadView),
            Choice::Genre => (Label::ViewGenre, Label::HeadView),
            Choice::RegionFirst => (Label::ViewRegionFirst, Label::HeadView),
            _ => (Label::ViewStore, Label::HeadView),
        };
        let rows = self.place.list(total, MENU_WINDOW, row);
        menu(language::string(title), note, rows, self.place.shift(total, MENU_WINDOW))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_offers_types_of_every_kind_the_store_lists() {
        for kind in server::store::games::KINDS {
            assert!(GameType::ALL.iter().any(|offered| offered.kind() == kind), "{kind:?}");
        }
    }

    #[test]
    fn a_value_and_its_place_agree_with_none_first() {
        let types = &GameType::ALL;
        assert_eq!((used(types, None), picked(types, 0)), (0, None));
        for offered in types {
            assert_eq!(picked(types, used(types, Some(offered))), Some(*offered));
        }
        assert_eq!(picked(types, types.len() + 1), None);
    }
}
