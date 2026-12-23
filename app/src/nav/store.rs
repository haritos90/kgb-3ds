//! The Store tab: homebrew apps and games to look through.

mod added;
pub mod adding;
mod ask;
mod card;
mod deeds;
mod details;
mod game_card;
mod games;
mod homebrew;
mod known;
mod marks;
mod options;
mod orders;
mod pages;
mod placing;
mod reading;
mod sheet;
mod shelf;
#[cfg(test)]
mod tests;
mod work;

use std::time::Instant;

use server::config::Check;
use server::games::play_later;
use server::region::CODES;
use server::store::shelf::Share;
use server::store::{Filter, Section, Sort};
use ui::Label;
use ui::model::controls::store::{DETAILS, OPTIONS, SECTION, VIEW};
use ui::model::{
    Action, AddedList, AddedPanel, Binding, Bottom, Focus, Key, Place, Search, Standing, StoreFilter, StoreItem,
    StoreList, StorePanel, StoreRow, StoreSection, Top,
};
use ui::pace::{Glide, Stamp};
use ui::screens::{self, STORE_LIST_ROWS};

use self::added::Added;
use self::details::Details;
use self::games::Games;
use self::homebrew::Homebrew;
use self::known::state_of;
use self::options::{Options, Target};
use self::pages::Choice;
pub use self::sheet::Sheet;
use self::work::Work;
use super::{Ask, Control, Effect, Frame, Keys, RowCursor, TextInput, cycle, link, titles};
use crate::app::App;
use crate::language;
use crate::period::{SLIDE, SLIDE_STEP};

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

/// What the keyboard was opened for.
enum Typing {
    Search,
    Link,
}

pub struct State {
    section: StoreSection,
    page: Page,
    homebrew: Homebrew,
    /// The added stores; an open one takes Homebrew's place.
    added: Added,
    games: Games,
    /// The keyboard that closes next is the search's.
    typing: Option<Typing>,
    /// The row of Options, or of View's values.
    place: Place,
    options: Options,
    details: Details,
    /// The row that Options or Details belongs to.
    opened: Option<Target>,
    work: Work,
    /// The filter pills above and the chips below, sliding.
    pills: Glide,
    chips: Glide,
    /// The console's region was told; games are read by it.
    has_published: bool,
}

/// Moves with the checks, and with Play later wherever changed.
pub fn stamp(app: &App, shown: Stamp) -> Stamp {
    let shown = shown.with(u64::from(app.homebrew.stamp())).with(u64::from(play_later::turn()));
    shown.with_hashed(&added::listed(app))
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
            added: Added::default(),
            games: Games::default(),
            typing: None,
            place: Place::default(),
            options: Options::default(),
            details: Details::default(),
            opened: None,
            work: Work::default(),
            pills: Glide::new(SLIDE, SLIDE_STEP),
            chips: Glide::new(SLIDE, SLIDE_STEP),
            has_published: false,
        })
    }

    /// When a slide steps, or something is read.
    pub fn until(&self) -> Option<Instant> {
        [self.pills.until(), self.chips.until(), self.games.until(), self.added.until()].into_iter().flatten().min()
    }

    /// Reads the games again, after another table or index.
    pub fn reload_games(&mut self) {
        self.games.reload();
    }

    /// Writes the Play later changes that closing cut off.
    pub fn keep_marks(&mut self, app: &App) {
        self.games.keep_marks(app);
    }

    /// Once a second: tells the pages, reads what went stale.
    pub fn tick(&mut self, app: &App, titles: &titles::State) {
        self.work.follow(app);
        self.follow_stores(app);
        self.games.follow_marks(app);
        let region = app.plat.region().and_then(|at| CODES.get(usize::from(at)).copied());
        app.state.shelf().publish(Share {
            apps: titles.apps().filter(|apps| !apps.is_unmarked()).map(|apps| self.work.correct(apps)),
            homebrew: state_of(app, Check::List),
            games: state_of(app, Check::Games),
            region,
        });
        self.has_published = true;
        // A failed reading waits until the tab shows.
        let is_due = titles.has_read() && self.games.has_installed(app);
        if is_due && !app.state.is_installing() && !self.games.has_failed() {
            self.follow(app, titles);
        }
    }

    fn follow(&mut self, app: &App, titles: &titles::State) {
        self.homebrew.is_misread = titles.has_misread();
        self.homebrew.follow(titles.apps().map(|apps| self.work.correct(apps)));
        if self.has_published {
            self.games.follow(app, app.state.settings().store_region);
        }
    }

    /// Follows the lists, slides the filters, fits Details.
    pub fn prepare(&mut self, frame: &Frame, titles: &titles::State) {
        self.work.follow(frame.app);
        self.follow_stores(frame.app);
        self.follow(frame.app, titles);
        self.added.follow(frame, titles, self.work.turn(), self.page == Page::Details);
        self.slide_filters(frame.now);
        self.follow_opened();
        self.follow_options(frame.app);
        self.fit_details(frame);
    }

    fn chosen(&self) -> &Chosen {
        match self.section {
            StoreSection::Homebrew => &self.apps().chosen,
            StoreSection::Games => &self.games.chosen,
        }
    }

    fn chosen_mut(&mut self) -> &mut Chosen {
        match self.section {
            StoreSection::Homebrew => &mut self.apps_mut().chosen,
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
            StoreSection::Homebrew => self.apps().narrowed().shown.len(),
            StoreSection::Games => self.games.total(),
        }
    }

    fn select(&mut self) {
        match self.section {
            StoreSection::Homebrew => self.apps_mut().select(),
            StoreSection::Games => self.games.select(),
        }
    }

    fn sort(&self) -> Sort {
        match self.section {
            StoreSection::Homebrew => self.apps().sort,
            StoreSection::Games => self.games.sort(),
        }
    }

    fn sort_mut(&mut self) -> &mut Sort {
        match self.section {
            StoreSection::Homebrew => &mut self.apps_mut().sort,
            StoreSection::Games => self.games.sort_mut(),
        }
    }

    /// The row under the cursor, once read.
    fn item(&self, frame: &Frame) -> Option<StoreItem> {
        let (at, date) = (self.chosen().cursor.cursor(), frame.settings.date);
        match self.section {
            StoreSection::Homebrew => {
                let app = self.apps().app(at)?;
                Some(StoreItem::App(self.described(card::detail(app, date))))
            }
            StoreSection::Games => {
                let line = self.games.line(at)?;
                Some(StoreItem::Game(game_card::detail(line, self.games.has_table(), date)))
            }
        }
    }

    fn has_item(&self) -> bool {
        let at = self.chosen().cursor.cursor();
        match self.section {
            StoreSection::Homebrew => self.apps().app(at).is_some(),
            StoreSection::Games => self.games.line(at).is_some(),
        }
    }

    /// Slides the filters toward the one in use.
    fn slide_filters(&mut self, now: Instant) {
        let (locale, chosen, counts) = (language::locale(), filter(self.chosen().filter), self.counts());
        let (search, was) = (self.chosen().search.text(), self.pills.target());
        let slid = self.chips.target();
        let (pills, chips) = if self.added.id().is_some() {
            let pills = screens::added_pills_rest(locale, (&self.added.name(), chosen), &counts, search, was);
            (pills, screens::added_chips_rest(locale.language, chosen, slid))
        } else {
            let chosen = (self.section, chosen);
            let pills = screens::store_pills_rest(locale, chosen, &counts, search, was);
            (pills, screens::store_chips_rest(locale.language, chosen, slid))
        };
        self.pills.aim(pills, now);
        self.chips.aim(chips, now);
        self.pills.build(now);
        self.chips.build(now);
    }

    /// Puts the filters at rest, for another section.
    fn rest_filters(&mut self) {
        (self.pills, self.chips) = (Glide::new(SLIDE, SLIDE_STEP), Glide::new(SLIDE, SLIDE_STEP));
    }

    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        match self.page {
            Page::Panel => return self.panel_input(frame.app, keys),
            Page::Options => return self.options_input(frame.app, keys),
            Page::View { at } => self.view_input(keys, at),
            Page::Values { of, at } => return self.values_input(frame.app, keys, of, at),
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
        let filters = self.filters();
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
            self.show_at((self.section_at() + 1) % self.sections());
        } else if keys.is_pressed(VIEW.key) {
            self.page = Page::View { at: RowCursor::default() };
        } else if keys.is_pressed(OPTIONS.key) {
            self.open_options(app);
        } else if keys.is_pressed(DETAILS.key) && self.has_item() {
            self.details.open();
            self.open_on_row(Page::Details);
        }
        Effect::None
    }

    /// Opens the keyboard, holding the search so far.
    fn ask_search(&mut self) -> Effect {
        self.typing = Some(Typing::Search);
        let hint = language::text(Label::KeyboardSearch);
        Effect::Type(TextInput { hint, initial: self.chosen().search.text().to_string() })
    }

    /// The control clears a search, else asks for one.
    fn search_touched(&mut self) -> Effect {
        if self.chosen_mut().search.clear() { Effect::None } else { self.ask_search() }
    }

    /// Opens the keyboard for an added store's link.
    pub fn ask_link(&mut self) -> TextInput {
        self.typing = Some(Typing::Link);
        link::keyboard()
    }

    /// Whether the keyboard is open for this tab.
    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Takes a link or a search; no text changes nothing.
    pub fn typed(&mut self, app: &App, text: Option<String>) -> Option<Ask> {
        let (typing, text) = self.typing.take().zip(text)?;
        match typing {
            Typing::Link => return Some(adding::entry(app, &text)),
            Typing::Search => self.search_for(&text),
        }
        None
    }

    /// Narrows to `text`, from the top.
    fn search_for(&mut self, text: &str) {
        self.chosen_mut().search.set(text);
        if self.section == StoreSection::Homebrew {
            self.apps_mut().go_to_top();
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
            Page::Options => self.ready_act().map(|_| choose).into_iter().chain([back]).collect(),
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

    fn row(&self, at: usize, frame: &Frame) -> StoreRow {
        let date = frame.settings.date;
        let row = match self.section {
            StoreSection::Homebrew => self.apps().app(at).map(|app| {
                let region = self.twin(at).map_or_default(|_| language::string(Label::StripHomebrew));
                StoreRow { region, ..card::row(app, self.apps().sort.key, date) }
            }),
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
            StoreSection::Homebrew => self.apps().category.is_some(),
            StoreSection::Games => self.games.is_narrowed(),
        };
        let list = StoreList {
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
        };
        match self.added.source() {
            Some(_) => Top::AddedStore(AddedList { store: self.added.name(), list }),
            None => Top::Store(list),
        }
    }

    pub fn bottom(&self, frame: &Frame) -> Bottom {
        match self.page {
            Page::Panel => self.panel_bottom(frame),
            Page::Options => self.options_bottom(frame.app),
            Page::View { at } => self.view_bottom(at),
            Page::Values { of, .. } => self.values_bottom(of),
            Page::Details => self.details_bottom(frame),
        }
    }

    fn panel_bottom(&self, frame: &Frame) -> Bottom {
        let (chosen, total, item) = (self.chosen(), self.total(), self.item(frame));
        let counted = [chosen.cursor.cursor() + 1, total].map(|count| language::count(count as u64));
        let position =
            if total == 0 { String::new() } else { language::fill(Label::PositionOf, &[&counted[0], &counted[1]]) };
        let action = |binding: Binding, is_enabled| Action { binding, is_primary: binding == DETAILS, is_enabled };
        let panel = StorePanel {
            section: self.section,
            position,
            filter: filter(chosen.filter),
            shift: self.chips.place(),
            is_searched: chosen.search.is_active(),
            actions: vec![action(DETAILS, item.is_some()), action(OPTIONS, true), action(VIEW, true)],
            item,
        };
        match self.added_store(frame) {
            Some(store) => {
                let twin = self.twin(chosen.cursor.cursor()).map_or_default(str::to_string);
                Bottom::AddedStore(Box::new(AddedPanel { panel, twin, store }))
            }
            None => Bottom::StorePanel(panel),
        }
    }

    /// The bytes each section holds beside the tables.
    #[cfg(test)]
    pub fn bytes(&self) -> [usize; 2] {
        [size_of::<State>() + self.homebrew.bytes(), self.games.bytes()]
    }
}
