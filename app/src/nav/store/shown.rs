//! The tab's keys and both its screens.

use server::store::words::named;
use ui::Label;
use ui::model::controls::store::{OPTIONS, SHOTS, STORE, VIEW};
use ui::model::{
    Action, AddedList, AddedPanel, Binding, Bottom, Focus, Key, Line, StoreList, StorePanel, StoreRow, StoreSection,
    Top,
};
use ui::screens::STORE_LIST_ROWS;

use super::{Page, State, card, filter, game_card, pages};
use crate::language;
use crate::nav::{Control, Frame};

impl State {
    /// The bottom line: keys where they act.
    pub fn controls(&self, frame: &Frame) -> Vec<Control> {
        let back = Control::hint(&[Key::B], language::text(Label::HintBack));
        let choose = Control::hint(&[Key::A], language::text(Label::HintChoose));
        match self.page {
            Page::Panel => {
                let store = (self.section == StoreSection::Homebrew && self.sections() > 1)
                    .then(|| Control::listed(&[STORE.key], STORE.label));
                let is_searched = self.chosen().search.is_active();
                let clear = is_searched.then(|| Control::named(&[Key::B], Label::ControlClearSearch));
                [Control::bound(&OPTIONS)].into_iter().chain(store).chain(clear).collect()
            }
            Page::Options => self.ready_act().map(|_| choose).into_iter().chain([back]).collect(),
            Page::View { .. } | Page::Values { .. } => vec![choose, back],
            Page::Details { .. } => self.run_control(frame.app).into_iter().chain([back]).collect(),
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
        let is_narrowed = match self.section {
            StoreSection::Homebrew => self.apps().category.is_some(),
            StoreSection::Games => self.games.is_narrowed(),
        };
        let list = StoreList {
            section: self.section,
            title: String::new(),
            summary: pages::order_label(self.sort()),
            search: chosen.search.text().to_string(),
            check: self.check(frame.app),
            is_narrowed,
            has_table: self.has_table(),
            filter: filter(chosen.filter),
            shelves: Vec::new(),
            shelf_at: 0,
            shift: self.pills.place(),
            focus: self.focus(),
            counts: self.counts(),
            rows: chosen.cursor.list(self.total(), STORE_LIST_ROWS, |at| self.row(at, frame)),
        };
        match self.added_id().and_then(|_| self.added.source()) {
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
            Page::Details { .. } => self.details_bottom(frame),
            Page::Shots { .. } => self.shots_bottom(),
        }
    }

    fn panel_bottom(&self, frame: &Frame) -> Bottom {
        let (chosen, total, item) = (self.chosen(), self.total(), self.item(frame));
        let counted = [chosen.cursor.cursor() + 1, total].map(|count| language::count(count as u64));
        // A search's older rows are not all it finds.
        let is_counted = total > 0 && (self.section == StoreSection::Homebrew || self.games.is_whole());
        let position =
            if is_counted { language::fill(Label::PositionOf, &[&counted[0], &counted[1]]) } else { String::new() };
        let action = |binding: Binding, is_enabled| Action { binding, is_primary: binding == OPTIONS, is_enabled };
        let panel = StorePanel {
            section: self.section,
            title: String::new(),
            position,
            filter: filter(chosen.filter),
            shelves: Vec::new(),
            shelf_at: 0,
            shift: self.chips.place(),
            is_searched: chosen.search.is_active(),
            actions: vec![action(OPTIONS, true), action(SHOTS, self.has_app()), action(VIEW, true)],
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
}
