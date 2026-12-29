//! The tab's keys and both its screens.

use std::time::Instant;

use server::store::Filter;
use server::store::catalog::StorePlatform;
use server::store::words::named;
use ui::Label;
use ui::model::controls::store::{DOWNLOAD, OPTIONS, PLATFORM, RETRY, SHOTS, STORE, VIEW};
use ui::model::{
    Action, AddedList, AddedPanel, Binding, Bottom, Focus, Key, Line, StoreFilter, StoreList, StorePanel, StoreRow,
    StoreSection, Tab, Top,
};
use ui::pace::Glide;
use ui::screens::{self, STORE_LIST_ROWS};

use super::pages::Choice;
use super::retro::RetroShelf;
use super::{Page, State, card, game_card, pages, platforms};
use crate::language;
use crate::nav::{Control, Frame};
use crate::period::{SLIDE, SLIDE_STEP};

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
    /// Switches to `tab`'s section, if a store tab.
    pub fn enter_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Homebrew => self.enter(StoreSection::Homebrew),
            Tab::Store => self.enter(StoreSection::Games),
            _ => {}
        }
    }

    /// Cancels active store workers when leaving Store or Homebrew.
    pub fn leave_tab(&mut self, leaving: Tab) {
        self.shots.close();
        if leaving == Tab::Store {
            self.games.close_search();
            self.media.cancel();
            self.retro.cancel_load();
        }
    }

    /// Whether cross-platform bookmarks should load on this page.
    pub(super) fn should_load_bookmarks(&self) -> bool {
        self.section == StoreSection::Games
            && (self.retro.is_retro()
                || matches!(self.page, Page::Values { of: Choice::Platform | Choice::MorePlatforms, .. }))
    }

    /// Whether the active Store platform uses the retro catalog.
    pub(super) fn is_retro(&self) -> bool {
        self.section == StoreSection::Games && self.retro.is_retro()
    }

    /// Switches Store to `platform`, preserving Play later when bookmarked.
    pub(super) fn set_platform(&mut self, platform: StorePlatform) {
        let was_later = if self.is_retro() {
            self.retro.shelf == RetroShelf::PlayLater
        } else {
            self.games.chosen.filter == Filter::PlayLater
        };
        self.retro.set_platform(platform);
        if was_later && self.retro.bookmarks().count_for_store_platform(platform) > 0 {
            if platform.uses_native_kgg5() {
                self.games.chosen.filter = Filter::PlayLater;
            } else {
                self.retro.shelf = RetroShelf::PlayLater;
                self.retro.rebuild();
            }
        }
        self.rest_filters();
    }

    /// Slides the filters toward the one in use.
    pub(super) fn slide_filters(&mut self, now: Instant) {
        let (locale, chosen, counts) = (language::locale(), filter(self.chosen().filter), self.counts());
        let (search, was, slid) = (self.chosen().search.text(), self.pills.target(), self.chips.target());
        let (pills, chips) = if self.is_retro() {
            let title = platforms::short_name(self.retro.platform());
            let shelves = self.retro.shelf_names();
            let at = self.retro.shelf_at();
            let pills = screens::store_shelf_pills_rest(locale, &title, &shelves, at, &counts, search, was);
            (pills, screens::store_shelf_chips_rest(&shelves, at, slid))
        } else if self.added_id().is_some() {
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
    pub(super) fn rest_filters(&mut self) {
        (self.pills, self.chips) = (Glide::new(SLIDE, SLIDE_STEP), Glide::new(SLIDE, SLIDE_STEP));
    }
    /// The bottom line: keys where they act.
    pub fn controls(&self, frame: &Frame) -> Vec<Control> {
        let back = Control::hint(&[Key::B], language::text(Label::HintBack));
        let choose = Control::hint(&[Key::A], language::text(Label::HintChoose));
        match self.page {
            Page::Panel => {
                let first = if self.is_retro() && !self.retro.has_table() && !self.retro.is_busy() {
                    if self.retro.can_download() {
                        Control::listed(&[DOWNLOAD.key], DOWNLOAD.label)
                    } else if self.retro.can_retry() {
                        Control::listed(&[RETRY.key], RETRY.label)
                    } else {
                        Control::bound(&OPTIONS)
                    }
                } else {
                    Control::bound(&OPTIONS)
                };
                let mut out = vec![first];
                if self.chosen().search.is_active() {
                    out.push(Control::named(&[Key::B], Label::ControlClearSearch));
                } else {
                    match self.section {
                        StoreSection::Homebrew if self.sections() > 1 => {
                            out.push(Control::listed(&[STORE.key], STORE.label));
                        }
                        StoreSection::Games => out.push(Control::listed(&[PLATFORM.key], PLATFORM.label)),
                        StoreSection::Homebrew => {}
                    }
                }
                out
            }
            Page::Options => {
                let mut out = Vec::new();
                if self.ready_act().is_some() {
                    out.push(choose);
                }
                out.push(back);
                out
            }
            Page::View { .. } | Page::Values { .. } => vec![choose, back],
            Page::Details { .. } => {
                let mut out = Vec::new();
                if let Some(run) = self.run_control(frame.app) {
                    out.push(run);
                }
                out.push(back);
                out
            }
            Page::Shots { .. } => vec![back],
        }
    }

    /// What the open page acts on.
    fn focus(&self) -> Focus {
        match self.page {
            Page::Options => Focus::Item,
            Page::View { .. } | Page::Values { .. } => Focus::List,
            Page::Panel | Page::Details { .. } | Page::Shots { .. } => Focus::None,
        }
    }

    /// What an install of the section's `name` does now.
    pub(super) fn doing(&self, name: &str) -> Option<Line> {
        (!self.work.is_idle()).then(|| self.work.doing(&self.origin(), &named(name))).flatten()
    }

    fn row(&self, at: usize, frame: &Frame) -> StoreRow {
        let date = frame.settings.date;
        let row = match self.section {
            StoreSection::Homebrew => self.apps().app(at).map(|app| {
                let region = self.twin(at).map_or_default(|_| language::string(Label::StripHomebrew));
                let icon = self.has_icons().then(|| self.icons.row(&app.release.name)).flatten();
                let doing = self.doing(&app.release.name);
                StoreRow { region, icon, doing, ..card::row(app, self.apps().sort.key, date) }
            }),
            StoreSection::Games if self.retro.is_retro() => self.retro.row(at),
            StoreSection::Games => self
                .games
                .line(at)
                .map(|line| game_card::row(line, self.games.has_table(), self.games.shown_sort().key, date)),
        };
        // A row past those read so far is empty.
        row.unwrap_or_default()
    }

    pub fn top(&self, frame: &Frame) -> Top {
        match self.page {
            Page::Details { .. } => return self.details.top(),
            Page::Shots { .. } => return self.shots_top(),
            _ => {}
        }
        let chosen = self.chosen();
        let is_retro = self.is_retro();
        let is_narrowed = match self.section {
            StoreSection::Homebrew => self.apps().category.is_some(),
            StoreSection::Games if is_retro => self.retro.is_narrowed(),
            StoreSection::Games => self.games.is_narrowed(),
        };
        let title = if self.section == StoreSection::Games && self.retro.platform() != StorePlatform::ThreeDs {
            platforms::short_name(self.retro.platform())
        } else {
            String::new()
        };
        let summary = if is_retro { platforms::sort_summary(self.retro.sort) } else { pages::order_label(self.sort()) };
        let (shelves, shelf_at, shown_filter) = if is_retro {
            let later =
                if self.retro.shelf == RetroShelf::PlayLater { StoreFilter::PlayLater } else { StoreFilter::All };
            (self.retro.shelf_names(), self.retro.shelf_at(), later)
        } else {
            (Vec::new(), 0, filter(chosen.filter))
        };
        let list = StoreList {
            section: self.section,
            title,
            summary,
            search: chosen.search.text().to_string(),
            check: self.check(frame.app),
            is_narrowed,
            has_table: self.has_table(),
            filter: shown_filter,
            shelves,
            shelf_at,
            shift: self.pills.place(),
            focus: self.focus(),
            counts: self.counts(),
            rows: chosen.cursor.list(self.total(), STORE_LIST_ROWS, |at| self.row(at, frame)),
        };
        match self.added_id().and_then(|_| self.added.source()) {
            Some(_) => Top::AddedStore(Box::new(AddedList { store: self.added.name(), list })),
            None => Top::Store(list),
        }
    }

    pub fn bottom(&self, frame: &Frame) -> Bottom {
        match self.page {
            Page::Panel => self.panel_bottom(frame),
            Page::Options => self.options_bottom(frame.app),
            Page::View { at } => self.view_bottom(at),
            Page::Values { of, .. } => self.values_bottom(of, !frame.app.plat.is_new_3ds()),
            Page::Details { .. } => self.details_bottom(frame),
            Page::Shots { .. } => self.shots_bottom(),
        }
    }

    fn panel_bottom(&self, frame: &Frame) -> Bottom {
        let (chosen, total, item) = (self.chosen(), self.total(), self.item(frame));
        let is_retro = self.is_retro();
        let counted = [chosen.cursor.cursor() + 1, total].map(|count| language::count(count as u64));
        // A search's older rows are not all it finds.
        let is_counted = total > 0 && (self.section == StoreSection::Homebrew || is_retro || self.games.is_whole());
        let position =
            if is_counted { language::fill(Label::PositionOf, &[&counted[0], &counted[1]]) } else { String::new() };
        let action = |binding: Binding, is_enabled| Action { binding, is_primary: binding == OPTIONS, is_enabled };
        let third = if is_retro && self.retro.can_download() {
            action(DOWNLOAD, !self.retro.is_busy())
        } else if is_retro && self.retro.can_retry() {
            action(RETRY, !self.retro.is_busy())
        } else {
            action(SHOTS, self.has_shots_target())
        };
        let title = if self.section == StoreSection::Games && self.retro.platform() != StorePlatform::ThreeDs {
            platforms::short_name(self.retro.platform())
        } else {
            String::new()
        };
        let (shelves, shelf_at, shown_filter) = if is_retro {
            let later =
                if self.retro.shelf == RetroShelf::PlayLater { StoreFilter::PlayLater } else { StoreFilter::All };
            (self.retro.shelf_names(), self.retro.shelf_at(), later)
        } else {
            (Vec::new(), 0, filter(chosen.filter))
        };
        let panel = StorePanel {
            section: self.section,
            title,
            position,
            filter: shown_filter,
            shelves,
            shelf_at,
            shift: self.chips.place(),
            is_searched: chosen.search.is_active(),
            actions: vec![action(OPTIONS, true), third, action(VIEW, true)],
            item,
        };
        match self.added_store(frame) {
            Some(store) => {
                let twin = self.twin(chosen.cursor.cursor()).map_or_default(str::to_string);
                Bottom::AddedStore(Box::new(AddedPanel { panel, twin, store }))
            }
            None => Bottom::StorePanel(Box::new(panel)),
        }
    }
}
