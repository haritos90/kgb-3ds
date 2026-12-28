//! The Store tab: homebrew apps and games to look through.

mod added;
pub mod adding;
mod answered;
mod ask;
mod card;
mod deeds;
mod details;
mod extras;
mod game_card;
mod games;
mod homebrew;
mod icons;
mod known;
mod marks;
mod media;
mod options;
mod orders;
mod pages;
mod placing;
mod platforms;
mod reading;
mod retro;
mod retro_card;
mod search;
mod sheet;
mod shelf;
mod shots;
mod shown;
#[cfg(test)]
mod tests;
mod views;
mod work;

use std::time::Instant;

use server::config::Check;
use server::games::play_later;
use server::region::CODES;
use server::store::catalog::bookmarks;
use server::store::shelf::Share;
use server::store::sources::identity::StoreId;
use server::store::{Filter, Section, Sort};
use ui::model::controls::store::{OPTIONS, PLATFORM, SHOTS, STORE, VIEW};
use ui::model::{Key, Line, LineField, Place, Search, StoreDetail, StoreFilter, StoreItem, StoreSection, Tab};
use ui::pace::{Glide, Stamp};
use ui::screens::STORE_LIST_ROWS;

use self::added::Added;
use self::details::Details;
use self::extras::Extras;
use self::games::Games;
use self::homebrew::Homebrew;
pub use self::homebrew::{HomebrewUpdates, OutdatedApp};
use self::icons::RowIcons;
use self::known::state_of;
use self::media::GameMedia;
use self::options::{Options, Target};
use self::pages::Choice;
use self::retro::Retro;
pub use self::sheet::Sheet;
use self::shots::Shots;
use self::work::Work;
use super::{Ask, Effect, Frame, Keys, RowCursor, cycle, link, titles};
use crate::app::App;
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
    /// The values of View's row `of`, or directly from SELECT.
    Values {
        of: Choice,
        at: Option<RowCursor>,
    },
    Details {
        is_from_options: bool,
    },
    Shots {
        is_from_options: bool,
    },
}

impl Page {
    /// Where Back leads from a page that Options may open.
    fn behind(is_from_options: bool) -> Page {
        if is_from_options { Page::Options } else { Page::Panel }
    }
}

/// How a section is filtered, searched and scrolled.
#[derive(Default)]
struct Chosen {
    filter: Filter,
    search: Search,
    /// What it was before the keys opened.
    before: Option<search::Before>,
    cursor: RowCursor,
}

/// Per-tab navigation state kept for the inactive store tab.
struct SectionUi {
    page: Page,
    place: Place,
    opened: Option<Target>,
    options: Options,
    details: Details,
    pills: Glide,
    chips: Glide,
}

impl SectionUi {
    fn new() -> SectionUi {
        SectionUi {
            page: Page::Panel,
            place: Place::default(),
            opened: None,
            options: Options::default(),
            details: Details::default(),
            pills: Glide::new(SLIDE, SLIDE_STEP),
            chips: Glide::new(SLIDE, SLIDE_STEP),
        }
    }
}

pub struct State {
    section: StoreSection,
    page: Page,
    homebrew: Homebrew,
    /// The added stores; an open one takes Homebrew's place.
    added: Added,
    games: Games,
    /// Multi-platform retro catalog and cross-platform bookmarks.
    retro: Retro,
    /// The keys type an added store's link.
    is_typing_link: bool,
    /// The row of Options, or of View's values.
    place: Place,
    options: Options,
    details: Details,
    extras: Extras,
    media: GameMedia,
    shots: Shots,
    icons: RowIcons,
    /// The row that Options or Details belongs to.
    opened: Option<Target>,
    work: Work,
    /// The filter pills above and the chips below, sliding.
    pills: Glide,
    chips: Glide,
    /// Navigation state kept for the other tab (Homebrew or Store).
    other: SectionUi,
    /// The console's region was told; games are read by it.
    has_published: bool,
}

/// Moves with the checks, and with Play later wherever changed.
pub fn stamp(app: &App, shown: Stamp) -> Stamp {
    let shown = shown
        .with(u64::from(app.homebrew.stamp()))
        .with(u64::from(play_later::turn()))
        .with(u64::from(bookmarks::turn()));
    shown.with_hashed(&added::listed(app))
}

fn filter(filter: Filter) -> StoreFilter {
    match filter {
        Filter::All => StoreFilter::All,
        Filter::Installed => StoreFilter::Installed,
        Filter::Updates => StoreFilter::Updates,
        Filter::New => StoreFilter::New,
        Filter::Essentials => StoreFilter::Essentials,
        Filter::NotInstalled => StoreFilter::NotInstalled,
        Filter::PlayLater => StoreFilter::PlayLater,
    }
}

impl State {
    pub fn new() -> Box<State> {
        Box::new(State {
            section: StoreSection::default(),
            page: Page::Panel,
            homebrew: Homebrew::default(),
            added: Added::default(),
            games: Games::default(),
            retro: Retro::default(),
            is_typing_link: false,
            place: Place::default(),
            options: Options::default(),
            details: Details::default(),
            extras: Extras::default(),
            media: GameMedia::default(),
            shots: Shots::default(),
            icons: RowIcons::default(),
            opened: None,
            work: Work::default(),
            pills: Glide::new(SLIDE, SLIDE_STEP),
            chips: Glide::new(SLIDE, SLIDE_STEP),
            other: SectionUi::new(),
            has_published: false,
        })
    }

    /// Switches to `tab`'s section, if a store tab.
    pub fn enter_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Homebrew => self.enter(StoreSection::Homebrew),
            Tab::Store => self.enter(StoreSection::Games),
            _ => {}
        }
    }

    /// Switches between Homebrew and Store, keeping each tab's own page.
    pub fn enter(&mut self, section: StoreSection) {
        if self.section == section {
            return;
        }
        if section != StoreSection::Games {
            self.games.close_search();
        }
        std::mem::swap(&mut self.page, &mut self.other.page);
        std::mem::swap(&mut self.place, &mut self.other.place);
        std::mem::swap(&mut self.opened, &mut self.other.opened);
        std::mem::swap(&mut self.options, &mut self.other.options);
        std::mem::swap(&mut self.details, &mut self.other.details);
        std::mem::swap(&mut self.pills, &mut self.other.pills);
        std::mem::swap(&mut self.chips, &mut self.other.chips);
        self.section = section;
    }

    /// The open added store when the Homebrew tab is showing.
    pub(super) fn added_id(&self) -> Option<StoreId> {
        (self.section == StoreSection::Homebrew).then(|| self.added.id()).flatten()
    }

    /// When a slide steps, or something is read.
    pub fn until(&self) -> Option<Instant> {
        let reading = match self.section {
            StoreSection::Homebrew => self.added.until(),
            StoreSection::Games => self.games.until(),
        };
        [self.pills.until(), self.chips.until(), reading].into_iter().flatten().min()
    }

    /// Reads the games again, after another table or index.
    pub fn reload_games(&mut self) {
        self.games.reload();
    }

    /// Writes the Play later changes that closing cut off.
    pub fn keep_marks(&mut self, app: &App) {
        self.games.keep_marks(app);
        self.retro.keep_bookmarks(app);
    }

    /// Once a second: tells the pages, reads what went stale.
    pub fn tick(&mut self, app: &App, titles: &titles::State) {
        self.work.follow(app);
        self.follow_stores(app);
        self.games.follow_marks(app);
        self.retro.follow_bookmarks(app);
        let region = app.plat.region().and_then(|at| CODES.get(usize::from(at)).copied());
        app.state.shelf().publish(Share {
            apps: titles.apps().filter(|apps| !apps.is_unmarked()).map(|apps| self.work.correct(apps)),
            homebrew: state_of(app, Check::List),
            games: state_of(app, Check::Games),
            region,
        });
        self.has_published = true;
        self.sync_homebrew(titles);
        // A failed reading waits until the tab shows.
        let is_due = titles.has_read() && self.games.has_installed(app);
        if is_due && !app.state.is_installing() && !self.games.has_failed() {
            self.games.follow(app, app.state.settings().store_region);
        }
    }

    fn follow(&mut self, app: &App, titles: &titles::State) {
        self.sync_homebrew(titles);
        self.retro.follow(app);
        if self.has_published && !self.retro.is_retro() {
            self.games.follow(app, app.state.settings().store_region);
        }
    }

    /// The signed table's apps being installed, for Titles.
    pub fn under_way(&mut self, app: &App) -> Vec<(String, Line)> {
        self.work.follow_runs(app);
        self.work.of_table()
    }

    /// Follows the lists, slides the filters, fits Details.
    pub fn prepare(&mut self, frame: &Frame, titles: &titles::State) {
        self.work.follow(frame.app);
        self.follow_stores(frame.app);
        self.follow(frame.app, titles);
        let is_detail = self.section == StoreSection::Homebrew && matches!(self.page, Page::Details { .. });
        self.added.follow(frame, titles, self.work.turn(), is_detail);
        self.slide_filters(frame.now);
        self.follow_opened();
        self.follow_icons(frame.app);
        self.follow_extras(frame.app);
        self.follow_game_media(frame.app);
        self.follow_shots(frame.app);
        self.follow_options(frame.app);
        self.fit_details(frame);
    }

    fn chosen(&self) -> &Chosen {
        match self.section {
            StoreSection::Homebrew => &self.apps().chosen,
            StoreSection::Games if self.retro.is_retro() => &self.retro.chosen,
            StoreSection::Games => &self.games.chosen,
        }
    }

    fn chosen_mut(&mut self) -> &mut Chosen {
        match self.section {
            StoreSection::Homebrew => &mut self.apps_mut().chosen,
            StoreSection::Games if self.retro.is_retro() => &mut self.retro.chosen,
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
            StoreSection::Games if self.retro.is_retro() => self.retro.total(),
            StoreSection::Games => self.games.total(),
        }
    }

    fn select(&mut self) {
        match self.section {
            StoreSection::Homebrew => self.apps_mut().select(),
            StoreSection::Games if self.retro.is_retro() => self.retro.select(),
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
                let icon = self.has_icons().then(|| self.icons.card(&app.release.name));
                let doing = self.doing(&app.release.name);
                Some(StoreItem::App(StoreDetail { icon, doing, ..self.described(card::detail(app, date)) }))
            }
            StoreSection::Games if self.retro.is_retro() => {
                Some(StoreItem::Game(self.retro.detail(at, !frame.app.plat.is_new_3ds())?))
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
            StoreSection::Games if self.retro.is_retro() => self.retro.entry_at(at).is_some(),
            StoreSection::Games => self.games.line(at).is_some(),
        }
    }

    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        match self.page {
            Page::Panel => return self.panel_input(frame.app, keys),
            Page::Options => return self.options_input(frame.app, keys),
            Page::View { at } => self.view_input(keys, at),
            Page::Values { of, at } => return self.values_input(frame.app, keys, of, at),
            Page::Details { is_from_options } if keys.is_pressed(Key::B) => {
                if self.section == StoreSection::Games {
                    self.games.clear_seek();
                }
                self.page = Page::behind(is_from_options);
            }
            Page::Details { .. } if keys.is_pressed(Key::A) => return self.run_sheet(frame.app),
            Page::Details { .. } => self.details.input(keys),
            Page::Shots { is_from_options } => self.shots_input(keys, is_from_options),
        }
        Effect::None
    }

    /// Arrows and chips filter; SELECT turns store or platform.
    fn panel_input(&mut self, app: &App, keys: &Keys) -> Effect {
        let total = self.total();
        self.chosen_mut().cursor.step(keys.up_down, total, STORE_LIST_ROWS);
        self.select();
        if self.is_retro() {
            if let Some(at) = keys.chip {
                self.retro.select_shelf_at(at);
            } else if keys.side != 0 {
                self.retro.step_shelf(keys.side);
            }
        } else {
            let filters = self.filters();
            let turned = (keys.side != 0).then(|| cycle(filters, self.chosen().filter, keys.side));
            if let Some(filter) = keys.chip.and_then(|at| filters.get(at).copied()).or(turned) {
                self.chosen_mut().filter = filter;
            }
        }
        if keys.is_pressed(Key::B) {
            if self.chosen_mut().search.clear() && self.is_retro() {
                self.retro.rebuild();
            }
        } else if keys.is_search {
            return self.search_touched();
        } else if keys.is_chord {
            return Effect::Search;
        } else if keys.is_pressed(STORE.key) && self.section == StoreSection::Homebrew && self.sections() > 1 {
            self.show_at((self.section_at() + 1) % self.sections());
        } else if keys.is_pressed(PLATFORM.key) && self.section == StoreSection::Games {
            self.open_platforms();
        } else if keys.is_pressed(VIEW.key) {
            self.page = Page::View { at: RowCursor::default() };
        } else if keys.is_pressed(OPTIONS.key) {
            self.open_options(app);
        } else if keys.is_pressed(SHOTS.key) && self.is_retro() && (self.retro.can_download() || self.retro.can_retry())
        {
            self.retro.start_load(app, true);
        } else if keys.is_pressed(SHOTS.key) && self.has_shots_target() {
            self.open_on_row(Page::Panel);
            self.open_shots();
        }
        Effect::None
    }

    /// The line for an added store's link.
    pub fn ask_link(&mut self) -> LineField {
        self.is_typing_link = true;
        link::line()
    }

    /// Whether the keys are open for this tab.
    pub fn is_typing(&self) -> bool {
        self.is_typing_link
    }

    /// Takes an added store's link; no text changes nothing.
    pub fn typed(&mut self, app: &App, text: Option<String>) -> Option<Ask> {
        self.is_typing_link = false;
        text.map(|text| adding::entry(app, &text))
    }

    /// The bytes each section holds beside the tables.
    #[cfg(test)]
    pub fn bytes(&self) -> [usize; 2] {
        [size_of::<State>() + self.homebrew.bytes(), self.games.bytes()]
    }
}
