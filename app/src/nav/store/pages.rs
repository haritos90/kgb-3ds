//! View, and the values its rows open.

use server::catalog::{Genre, Listed};
use server::config::RegionFirst;
use server::store::sources::{MOST_STORES, called};
use server::store::{Filter, Sort, SortKey};
use ui::Label;
use ui::lang::capitalized;
use ui::model::{Bottom, Cell, Grid, Key, MenuRow, Opens, Place, StoreSection, Tone};
use ui::screens::MENU_WINDOW;

use super::adding::Adding;
use super::options::{menu, menu_row};
use super::{Page, State, game_card};
use crate::app::App;
use crate::language;
use crate::nav::files::view::{direction_label, switch_cell};
use crate::nav::titles::facts::genre_label;
use crate::nav::{Ask, Effect, Keys, RowCursor};

/// The types offered, the most common first.
const KINDS: [Listed; 4] = [Listed::Game, Listed::VirtualConsole, Listed::DsiWare, Listed::Demo];

/// One row of the View page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Section,
    Sort(SortKey),
    Direction,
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
        Choice::Kind => named(picked(&KINDS, place).map(game_card::kind_label)),
        Choice::Genre => named(picked(&Genre::ALL, place).map(genre_label)),
        Choice::RegionFirst => RegionFirst::ALL.get(place).map_or_default(|region| region_name(*region)),
        Choice::Section | Choice::Category | Choice::Sort(_) | Choice::Direction | Choice::OnePerGame => String::new(),
    }
}

impl State {
    /// The rows of View for the section and its filter.
    fn choices(&self) -> Vec<Choice> {
        let filter = self.chosen().filter;
        // An added store counts no stars.
        let is_told = |key: &&SortKey| self.added.id().is_none() || **key != SortKey::Stars;
        let sorts = SortKey::of(self.listed(), filter).iter().filter(is_told).map(|key| Choice::Sort(*key));
        let rest: &[Choice] = match (self.section, filter) {
            (StoreSection::Homebrew, _) => &[Choice::Category],
            // Play later shows every copy marked.
            (StoreSection::Games, Filter::PlayLater) => &[Choice::Kind, Choice::Genre],
            (StoreSection::Games, _) => &[Choice::Kind, Choice::Genre, Choice::OnePerGame, Choice::RegionFirst],
        };
        [Choice::Section].into_iter().chain(sorts).chain([Choice::Direction]).chain(rest.iter().copied()).collect()
    }

    /// A or a tap applies a row; B goes back.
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
        let sort = self.sort_mut();
        match choice {
            // The same key keeps its direction.
            Choice::Sort(key) if key == sort.key => {}
            Choice::Sort(key) => *sort = Sort::by(key),
            Choice::Direction => sort.is_descending = !sort.is_descending,
            Choice::OnePerGame => self.games.is_one_per_game = !self.games.is_one_per_game,
            Choice::RegionFirst if !self.games.is_one_per_game => {}
            Choice::Section | Choice::Category | Choice::Kind | Choice::Genre | Choice::RegionFirst => {
                self.place = Place::at(self.used_of(choice).unwrap_or_default(), self.total_of(choice), MENU_WINDOW);
                self.page = Page::Values { of: choice, at };
            }
        }
    }

    pub(super) fn view_bottom(&self, at: RowCursor) -> Bottom {
        let sort = self.sort();
        let games = &self.games;
        let cell = |choice: &Choice| match choice {
            Choice::Section => opener(Label::ViewSection, self.section_name()),
            Choice::Sort(key) => Cell { is_current: *key == sort.key, ..cell(sort_label(*key), String::new()) },
            Choice::Direction => cell(Label::ViewOrder, direction_label(sort.is_descending).to_string()),
            Choice::Category => {
                opener(Label::ViewCategory, self.apps().category.as_deref().map_or_else(all, capitalized))
            }
            Choice::Kind => opener(
                Label::ViewType,
                games.kind.map_or_else(all, |kind| language::string(game_card::kind_label(kind))),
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

    /// A section's name; an added store's check beside it.
    fn section_row(&self, at: usize) -> MenuRow {
        let row = |name, value: Option<Label>, tone| {
            let opens = Opens::Value(at == self.section_at());
            menu_row(name, value.map_or_default(language::string), tone, opens, true)
        };
        if let Some(section) = StoreSection::ALL.get(at) {
            return row(language::string(section.label()), None, Tone::Muted);
        }
        let sources = self.added.sources();
        let Some(source) = sources.get(at - StoreSection::ALL.len()) else {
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
    fn total_of(&self, of: Choice) -> usize {
        match of {
            // The last row adds a store.
            Choice::Section => self.sections() + 1,
            Choice::Category => self.apps().narrowed().categories.len() + 1,
            Choice::Kind => KINDS.len() + 1,
            Choice::Genre => Genre::ALL.len() + 1,
            Choice::RegionFirst => RegionFirst::ALL.len(),
            Choice::Sort(_) | Choice::Direction | Choice::OnePerGame => 0,
        }
    }

    /// The place of the value in use, if offered.
    fn used_of(&self, of: Choice) -> Option<usize> {
        match of {
            Choice::Section => Some(self.section_at()),
            Choice::RegionFirst => RegionFirst::ALL.iter().position(|region| *region == self.games.region_first()),
            Choice::Category => match &self.apps().category {
                None => Some(0),
                Some(chosen) => {
                    let mut names = self.apps().narrowed().categories.iter().map(|(name, _)| name);
                    names.position(|name| name == chosen).map(|at| at + 1)
                }
            },
            Choice::Kind => Some(used(&KINDS, self.games.kind.as_ref())),
            Choice::Genre => Some(used(&Genre::ALL, self.games.genre.as_ref())),
            Choice::Sort(_) | Choice::Direction | Choice::OnePerGame => None,
        }
    }

    /// A or a tap picks a value, back on View.
    pub(super) fn values_input(&mut self, app: &App, keys: &Keys, of: Choice, at: RowCursor) -> Effect {
        if keys.is_pressed(Key::B) {
            self.page = Page::View { at };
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
        if of == Choice::Section && self.place.cursor() == self.sections() {
            // The row itself says why no more fits.
            return if app.stores.has_room() { Effect::Ask(Ask::AddStore(Adding::From)) } else { Effect::None };
        }
        self.apply(app, of, self.place.cursor());
        self.page = Page::View { at };
        Effect::None
    }

    /// Takes the value at `place` of row `of`.
    fn apply(&mut self, app: &App, of: Choice, place: usize) {
        match of {
            Choice::Section => self.show_at(place),
            Choice::Category => {
                let categories = &self.apps().narrowed().categories;
                let chosen = place.checked_sub(1).and_then(|at| categories.get(at)).map(|(name, _)| name.clone());
                self.apps_mut().category = chosen;
            }
            Choice::Kind => self.games.kind = picked(&KINDS, place),
            Choice::Genre => self.games.genre = picked(&Genre::ALL, place),
            Choice::RegionFirst => {
                if let Some(region) = RegionFirst::ALL.get(place) {
                    app.update_settings(|settings| settings.store_region = *region);
                    self.games.lead_with(*region);
                }
            }
            Choice::Sort(_) | Choice::Direction | Choice::OnePerGame => {}
        }
    }

    pub(super) fn values_bottom(&self, of: Choice) -> Bottom {
        let (total, used) = (self.total_of(of), self.used_of(of));
        let narrowed = self.apps().narrowed();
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
            Choice::Section => self.section_row(at),
            Choice::Category => category(at),
            _ => value(at),
        };
        let title = match of {
            Choice::Category => Label::ViewCategory,
            Choice::Kind => Label::ViewType,
            Choice::Genre => Label::ViewGenre,
            Choice::RegionFirst => Label::ViewRegionFirst,
            Choice::Section | Choice::Sort(_) | Choice::Direction | Choice::OnePerGame => Label::ViewSection,
        };
        let rows = self.place.list(total, MENU_WINDOW, row);
        menu(language::string(title), Label::HeadView, rows, self.place.shift(total, MENU_WINDOW))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_offers_every_type_the_store_lists() {
        let mut offered = KINDS.to_vec();
        let mut listed = server::store::games::KINDS.to_vec();
        for kinds in [&mut offered, &mut listed] {
            kinds.sort_by_key(|kind| kind.key());
        }
        assert_eq!(offered, listed);
    }

    #[test]
    fn a_value_and_its_place_agree_with_none_first() {
        assert_eq!((used(&KINDS, None), picked(&KINDS, 0)), (0, None));
        for kind in KINDS {
            assert_eq!(picked(&KINDS, used(&KINDS, Some(&kind))), Some(kind));
        }
        assert_eq!(picked(&KINDS, KINDS.len() + 1), None);
    }
}
