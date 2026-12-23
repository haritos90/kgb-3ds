//! The tab's keys and both its screens.

use ui::Label;
use ui::model::controls::store::{DETAILS, OPTIONS, SECTION, VIEW};
use ui::model::{
    Action, AddedList, AddedPanel, Binding, Bottom, Focus, Key, StoreList, StorePanel, StoreRow, StoreSection, Top,
};
use ui::screens::STORE_LIST_ROWS;

use super::details::SHOTS_KEY;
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
                let open = self.has_item().then(|| Control::bound(&DETAILS));
                let section = Control::listed(&[SECTION.key], SECTION.label);
                let is_searched = self.chosen().search.is_active();
                let clear = is_searched.then(|| Control::named(&[Key::B], Label::ControlClearSearch));
                open.into_iter().chain([section]).chain(clear).collect()
            }
            Page::Options => self.ready_act().map(|_| choose).into_iter().chain([back]).collect(),
            Page::View { .. } | Page::Values { .. } => vec![choose, back],
            Page::Details => {
                let shots = (!self.extras.shots().is_empty()).then(|| Control::named(&[SHOTS_KEY], Label::StoreShots));
                self.run_control(frame.app).into_iter().chain(shots).chain([back]).collect()
            }
            Page::Shots { .. } => self.shots_controls(),
        }
    }

    /// What the open page acts on.
    fn focus(&self) -> Focus {
        match self.page {
            Page::Options => Focus::Item,
            Page::View { .. } | Page::Values { .. } => Focus::List,
            Page::Panel | Page::Details | Page::Shots { .. } => Focus::None,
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
        // A row past those read so far is empty.
        row.unwrap_or_default()
    }

    pub fn top(&self, frame: &Frame) -> Top {
        match self.page {
            Page::Details => return self.details.top(),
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
            Page::Shots { .. } => self.shots_bottom(),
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
}
