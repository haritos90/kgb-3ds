//! The Store tab: homebrew apps and games to look through.

mod ask;
mod card;
mod deeds;
mod details;
mod game_card;
mod games;
mod homebrew;
mod options;
mod orders;
mod pages;
mod placing;
mod reading;
mod sheet;
#[cfg(test)]
mod tests;
mod work;

use std::mem;
use std::sync::Arc;
use std::time::Instant;

use server::config::Check;
use server::games::play_later;
use server::region::CODES;
use server::store::homebrew::Apps;
use server::store::shelf::Share;
use server::store::{CheckState, Counts, Filter, Section, Sort};
use ui::Label;
use ui::model::controls::store::{DETAILS, OPTIONS, SECTION, VIEW};
use ui::model::{
    Action, Binding, Bottom, Focus, Key, Place, Search, Standing, StoreCheck, StoreFilter, StoreItem, StoreList,
    StorePanel, StoreRow, StoreSection, Top,
};
use ui::pace::{Glide, Stamp};
use ui::screens::{self, STORE_LIST_ROWS};

use self::details::Details;
use self::games::Games;
use self::homebrew::Homebrew;
use self::options::Act;
use self::pages::Choice;
pub use self::sheet::Sheet;
use self::work::Work;
use super::fact_page::{self, Head};
use super::{Control, Effect, Frame, Keys, RowCursor, TextInput, cycle, titles};
use crate::app::App;
use crate::period::{SLIDE, SLIDE_STEP};
use crate::{homebrew as checks, language};

/// What the touch screen shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The selected row's card.
    Panel,
    /// The row's actions, the search and the check.
    Options,
    /// The section, its order and what narrows it.
    View {
        at: RowCursor,
    },
    /// The values of View's row `of`, which is `at`.
    Values {
        of: Choice,
        at: RowCursor,
    },
    Details,
}

/// How a section is filtered, searched and scrolled.
#[derive(Default)]
struct Chosen {
    filter: Filter,
    search: Search,
    cursor: RowCursor,
}

pub struct State {
    section: StoreSection,
    page: Page,
    homebrew: Homebrew,
    games: Games,
    /// The keyboard that closes next is the search's.
    is_typing: bool,
    /// The row of Options, or of View's values.
    place: Place,
    /// The rows Options opened with.
    acts: Vec<Act>,
    details: Details,
    work: Work,
    /// The filter pills above and the chips below, sliding.
    pills: Glide,
    chips: Glide,
    /// The console's region was told; games are read by it.
    has_published: bool,
}

/// How the last `check` of a section's table went.
fn state_of(app: &App, check: Check) -> CheckState {
    match app.homebrew.check_state(check) {
        checks::CheckState::Running => CheckState::Checking,
        checks::CheckState::Failed(_) => CheckState::Failed,
        checks::CheckState::Idle | checks::CheckState::Ok => {
            app.homebrew.last_checked(check).map_or(CheckState::Never, |_| CheckState::Current)
        }
    }
}

/// Moves with the checks, and with Play later wherever changed.
pub fn stamp(app: &App, shown: Stamp) -> Stamp {
    shown.with(u64::from(app.homebrew.stamp())).with(u64::from(play_later::turn()))
}

fn filter(filter: Filter) -> StoreFilter {
    match filter {
        Filter::All => StoreFilter::All,
        Filter::Installed => StoreFilter::Installed,
        Filter::Updates => StoreFilter::Updates,
        Filter::New => StoreFilter::New,
        Filter::NotInstalled => StoreFilter::NotInstalled,
        Filter::PlayLater => StoreFilter::PlayLater,
    }
}

/// A row past those read so far.
fn unread() -> StoreRow {
    StoreRow { name: String::new(), standing: Standing::Absent, detail: String::new(), region: String::new() }
}

impl State {
    pub fn new() -> Box<State> {
        Box::new(State {
            section: StoreSection::default(),
            page: Page::Panel,
            homebrew: Homebrew::default(),
            games: Games::default(),
            is_typing: false,
            place: Place::default(),
            acts: Vec::new(),
            details: Details::default(),
            work: Work::default(),
            pills: Glide::new(SLIDE, SLIDE_STEP),
            chips: Glide::new(SLIDE, SLIDE_STEP),
            has_published: false,
        })
    }

    /// When a slide steps, or a failed reading is retried.
    pub fn until(&self) -> Option<Instant> {
        [self.pills.until(), self.chips.until(), self.games.until()].into_iter().flatten().min()
    }

    /// Reads the games again, after another table or index.
    pub fn reload_games(&mut self) {
        self.games.reload();
    }

    /// Once a second: tells the pages, reads what went stale.
    pub fn tick(&mut self, app: &App, titles: &titles::State) {
        self.work.follow(app);
        let region = app.plat.region().and_then(|at| CODES.get(usize::from(at)).copied());
        app.state.shelf().publish(Share {
            apps: titles.apps().map(|apps| self.work.correct(apps)),
            homebrew: state_of(app, Check::List),
            games: state_of(app, Check::Games),
            region,
        });
        self.has_published = true;
        // A failed reading waits until the tab shows.
        if titles.has_read() && !app.state.is_installing() && !self.games.has_failed() {
            self.follow(app, titles.apps());
        }
    }

    fn follow(&mut self, app: &App, apps: Option<&Arc<Apps>>) {
        self.homebrew.follow(apps.map(|apps| self.work.correct(apps)));
        if self.has_published {
            self.games.follow(app, app.state.settings().store_region);
        }
    }

    /// Follows the lists, slides the filters, fits Details.
    pub fn prepare(&mut self, frame: &Frame, titles: &titles::State) {
        self.work.follow(frame.app);
        self.follow(frame.app, titles.apps());
        self.slide_filters(frame.now);
        if self.page == Page::Details {
            match self.groups(frame) {
                Some(groups) => self.details.fit(groups),
                None => self.page = Page::Panel,
            }
        }
    }

    fn chosen(&self) -> &Chosen {
        match self.section {
            StoreSection::Homebrew => &self.homebrew.chosen,
            StoreSection::Games => &self.games.chosen,
        }
    }

    fn chosen_mut(&mut self) -> &mut Chosen {
        match self.section {
            StoreSection::Homebrew => &mut self.homebrew.chosen,
            StoreSection::Games => &mut self.games.chosen,
        }
    }

    /// The server's section, which offers filters and orders.
    fn listed(&self) -> Section {
        match self.section {
            StoreSection::Homebrew => Section::Homebrew,
            StoreSection::Games => Section::Games,
        }
    }

    fn total(&self) -> usize {
        match self.section {
            StoreSection::Homebrew => self.homebrew.narrowed().shown.len(),
            StoreSection::Games => self.games.total(),
        }
    }

    fn select(&mut self) {
        match self.section {
            StoreSection::Homebrew => self.homebrew.select(),
            StoreSection::Games => self.games.select(),
        }
    }

    fn sort(&self) -> Sort {
        match self.section {
            StoreSection::Homebrew => self.homebrew.sort,
            StoreSection::Games => self.games.sort(),
        }
    }

    fn sort_mut(&mut self) -> &mut Sort {
        match self.section {
            StoreSection::Homebrew => &mut self.homebrew.sort,
            StoreSection::Games => self.games.sort_mut(),
        }
    }

    /// Rows each of the section's filters shows; empty while unread.
    fn counts(&self) -> Vec<usize> {
        let counts = match self.section {
            StoreSection::Homebrew => self.homebrew.counts(),
            StoreSection::Games => self.games.counts(),
        };
        let shown = |counts: Counts| Filter::of(self.listed()).iter().map(|filter| counts.of(*filter)).collect();
        counts.map_or_default(shown)
    }

    /// The row under the cursor, once read.
    fn item(&self, frame: &Frame) -> Option<StoreItem> {
        let (at, date) = (self.chosen().cursor.cursor(), frame.settings.date);
        match self.section {
            StoreSection::Homebrew => self.homebrew.app(at).map(|app| StoreItem::App(card::detail(app, date))),
            StoreSection::Games => {
                let line = self.games.line(at)?;
                Some(StoreItem::Game(game_card::detail(line, self.games.has_table(), date)))
            }
        }
    }

    fn has_item(&self) -> bool {
        let at = self.chosen().cursor.cursor();
        match self.section {
            StoreSection::Homebrew => self.homebrew.app(at).is_some(),
            StoreSection::Games => self.games.line(at).is_some(),
        }
    }

    /// The facts of the row under the cursor.
    fn groups(&self, frame: &Frame) -> Option<Vec<ui::model::FactGroup>> {
        Some(match self.item(frame)? {
            StoreItem::App(app) => card::groups(&app),
            StoreItem::Game(game) => game_card::groups(self.games.line(self.chosen().cursor.cursor())?, &game),
        })
    }

    /// Slides the filters toward the one in use.
    fn slide_filters(&mut self, now: Instant) {
        let (locale, chosen) = (language::locale(), (self.section, filter(self.chosen().filter)));
        let search = self.chosen().search.text();
        let pills = screens::store_pills_rest(locale, chosen, &self.counts(), search, self.pills.target());
        let chips = screens::store_chips_rest(locale.language, chosen, self.chips.target());
        self.pills.aim(pills, now);
        self.chips.aim(chips, now);
        self.pills.build(now);
        self.chips.build(now);
    }

    /// Shows `section` as it was left, its filters at rest.
    fn show_section(&mut self, section: StoreSection) {
        if section != self.section {
            self.section = section;
            (self.pills, self.chips) = (Glide::new(SLIDE, SLIDE_STEP), Glide::new(SLIDE, SLIDE_STEP));
        }
    }

    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        match self.page {
            Page::Panel => return self.panel_input(frame.app, keys),
            Page::Options => return self.options_input(frame.app, keys),
            Page::View { at } => self.view_input(keys, at),
            Page::Values { of, at } => self.values_input(frame.app, keys, of, at),
            Page::Details if keys.is_pressed(Key::B) => self.page = Page::Panel,
            Page::Details if keys.is_pressed(Key::A) => return self.run_sheet(frame.app),
            Page::Details => self.details.input(keys),
        }
        Effect::None
    }

    /// Arrows and chips move and filter; SELECT turns the section.
    fn panel_input(&mut self, app: &App, keys: &Keys) -> Effect {
        let total = self.total();
        self.chosen_mut().cursor.step(keys.up_down, total, STORE_LIST_ROWS);
        self.select();
        let filters = Filter::of(self.listed());
        let turned = (keys.side != 0).then(|| cycle(filters, self.chosen().filter, keys.side));
        if let Some(filter) = keys.chip.and_then(|at| filters.get(at).copied()).or(turned) {
            self.chosen_mut().filter = filter;
        }
        if keys.is_pressed(Key::B) {
            self.chosen_mut().search.clear();
        } else if keys.is_search {
            return self.search_touched();
        } else if keys.is_chord {
            return self.ask_search();
        } else if keys.is_pressed(SECTION.key) {
            self.show_section(self.section.next());
        } else if keys.is_pressed(VIEW.key) {
            self.page = Page::View { at: RowCursor::default() };
        } else if keys.is_pressed(OPTIONS.key) {
            (self.page, self.place, self.acts) = (Page::Options, Place::default(), self.acts(app));
        } else if keys.is_pressed(DETAILS.key) && self.has_item() {
            self.details.open();
            self.page = Page::Details;
        }
        Effect::None
    }

    /// Opens the keyboard, holding the search so far.
    fn ask_search(&mut self) -> Effect {
        self.is_typing = true;
        let hint = language::text(Label::KeyboardSearch);
        Effect::Type(TextInput { hint, initial: self.chosen().search.text().to_string() })
    }

    /// The control clears a search, else asks for one.
    fn search_touched(&mut self) -> Effect {
        if self.chosen_mut().search.clear() { Effect::None } else { self.ask_search() }
    }

    /// Whether the keyboard that closed was the search's.
    pub fn take_typing(&mut self) -> bool {
        mem::take(&mut self.is_typing)
    }

    /// Narrows to the text, from the top; none changes nothing.
    pub fn typed(&mut self, text: Option<String>) {
        let Some(text) = text else { return };
        self.chosen_mut().search.set(&text);
        if self.section == StoreSection::Homebrew {
            self.homebrew.go_to_top();
        }
        self.page = Page::Panel;
    }

    /// The bottom line: keys where they act.
    pub fn controls(&self, frame: &Frame) -> Vec<Control> {
        let back = Control::hint(&[Key::B], language::text(Label::HintBack));
        let choose = Control::hint(&[Key::A], language::text(Label::HintChoose));
        match self.page {
            Page::Panel => {
                let open = self.has_item().then(|| Control::bound(&DETAILS));
                let section = Control::listed(&[SECTION.key], SECTION.label);
                let is_searched = self.chosen().search.is_active();
                let clear = is_searched.then(|| Control::named(&[Key::B], Label::ControlClearSearch));
                open.into_iter().chain([section]).chain(clear).collect()
            }
            Page::Options => self.can_choose(frame.app).then_some(choose).into_iter().chain([back]).collect(),
            Page::View { .. } | Page::Values { .. } => vec![choose, back],
            Page::Details => self.run_control(frame.app).into_iter().chain([back]).collect(),
        }
    }

    /// What the open page acts on.
    fn focus(&self) -> Focus {
        match self.page {
            Page::Options => Focus::Item,
            Page::View { .. } | Page::Values { .. } => Focus::List,
            Page::Panel | Page::Details => Focus::None,
        }
    }

    fn has_table(&self) -> bool {
        match self.section {
            StoreSection::Homebrew => self.homebrew.has_table().unwrap_or_default(),
            StoreSection::Games => self.games.has_table(),
        }
    }

    /// How the list came, or that it is being read.
    fn check(&self, app: &App) -> StoreCheck {
        let (is_unread, check) = match self.section {
            StoreSection::Homebrew => (self.homebrew.has_table().is_none(), Check::List),
            StoreSection::Games => (self.games.is_unread(app), Check::Games),
        };
        match state_of(app, check).with_table(self.has_table()) {
            _ if is_unread => StoreCheck::Reading,
            CheckState::Never => StoreCheck::Never,
            CheckState::Current => StoreCheck::Current,
            CheckState::Checking => StoreCheck::Checking,
            CheckState::Failed => StoreCheck::Failed,
        }
    }

    fn row(&self, at: usize, frame: &Frame) -> StoreRow {
        let date = frame.settings.date;
        let row = match self.section {
            StoreSection::Homebrew => self.homebrew.app(at).map(|app| card::row(app, self.homebrew.sort.key, date)),
            StoreSection::Games => self
                .games
                .line(at)
                .map(|line| game_card::row(line, self.games.has_table(), self.games.shown_sort().key, date)),
        };
        row.unwrap_or_else(unread)
    }

    pub fn top(&self, frame: &Frame) -> Top {
        if self.page == Page::Details {
            return self.details.top();
        }
        let chosen = self.chosen();
        let is_narrowed = match self.section {
            StoreSection::Homebrew => self.homebrew.category.is_some(),
            StoreSection::Games => self.games.is_narrowed(),
        };
        Top::Store(StoreList {
            section: self.section,
            summary: pages::order_label(self.sort()),
            search: chosen.search.text().to_string(),
            check: self.check(frame.app),
            is_narrowed,
            has_table: self.has_table(),
            filter: filter(chosen.filter),
            shift: self.pills.place(),
            focus: self.focus(),
            counts: self.counts(),
            rows: chosen.cursor.list(self.total(), STORE_LIST_ROWS, |at| self.row(at, frame)),
        })
    }

    pub fn bottom(&self, frame: &Frame) -> Bottom {
        match self.page {
            Page::Panel => self.panel_bottom(frame),
            Page::Options => self.options_bottom(frame.app),
            Page::View { at } => self.view_bottom(at),
            Page::Values { of, .. } => self.values_bottom(of),
            Page::Details => {
                let (name, detail) = match self.item(frame) {
                    Some(StoreItem::App(app)) => (app.name, app.author),
                    Some(StoreItem::Game(game)) => (game.name, game.publisher),
                    None => Default::default(),
                };
                let (offset, total) = self.details.place();
                self.with_run(frame.app, fact_page::bottom(Head { name, detail, icon: None }, offset, total))
            }
        }
    }

    fn panel_bottom(&self, frame: &Frame) -> Bottom {
        let (chosen, total, item) = (self.chosen(), self.total(), self.item(frame));
        let counted = [chosen.cursor.cursor() + 1, total].map(|count| language::count(count as u64));
        let position =
            if total == 0 { String::new() } else { language::fill(Label::PositionOf, &[&counted[0], &counted[1]]) };
        let action = |binding: Binding, is_enabled| Action { binding, is_primary: binding == DETAILS, is_enabled };
        Bottom::StorePanel(StorePanel {
            section: self.section,
            position,
            filter: filter(chosen.filter),
            shift: self.chips.place(),
            is_searched: chosen.search.is_active(),
            actions: vec![action(DETAILS, item.is_some()), action(OPTIONS, true), action(VIEW, true)],
            item,
        })
    }

    /// The bytes each section holds beside the tables.
    #[cfg(test)]
    pub fn bytes(&self) -> [usize; 2] {
        [size_of::<State>() + self.homebrew.bytes(), self.games.bytes()]
    }
}
