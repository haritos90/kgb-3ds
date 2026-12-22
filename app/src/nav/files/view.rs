//! The View page: the list's order and its columns.

use server::config::Layout;
use server::config::Order;
use server::config::SortKey;
use server::platform::Entry;
use ui::Label;
use ui::model::{Bottom, Cell, Grid, Key, Switch};

use super::actions;
use super::{Keys, Origin, Page, State};

use crate::language;

/// One cell of the View page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Sort(SortKey),
    Direction,
    Sizes,
    Dates,
    Hidden,
}

const CHOICES: [Choice; 7] = [
    Choice::Sort(SortKey::Name),
    Choice::Sort(SortKey::Size),
    Choice::Sort(SortKey::Date),
    Choice::Direction,
    Choice::Sizes,
    Choice::Dates,
    Choice::Hidden,
];

pub(in crate::nav) fn key_label(key: SortKey) -> &'static str {
    language::text(match key {
        SortKey::Name => Label::ViewKeyName,
        SortKey::Size => Label::ViewKeySize,
        SortKey::Date => Label::ViewKeyDate,
    })
}

pub(in crate::nav) fn direction_label(is_descending: bool) -> &'static str {
    language::text(if is_descending { Label::ViewDescending } else { Label::ViewAscending })
}

/// Whether `entry` is listed at all.
pub fn shows(layout: Layout, entry: &Entry) -> bool {
    layout.has_hidden || !entry.is_concealed()
}

/// Such as "Name ↑" or "Size ↓".
pub fn label(layout: Layout) -> String {
    order_label(layout.order)
}

/// Such as "Name ↑" or "Size ↓".
pub(in crate::nav) fn order_label(order: Order) -> String {
    let way = if order.is_descending { Label::ViewOrderDescending } else { Label::ViewOrderAscending };
    language::fill(way, &[key_label(order.key)])
}

/// Ordered by `key`; the same key keeps its direction.
pub(in crate::nav) fn by_key(order: Order, key: SortKey) -> Order {
    if key == order.key { order } else { Order::by(key) }
}

/// A cell choosing `key` by `label`, marked while in use.
pub(in crate::nav) fn key_cell(order: Order, key: SortKey, label: &str) -> Cell {
    Cell {
        label: label.to_string(),
        value: String::new(),
        is_enabled: true,
        is_current: key == order.key,
        opens_more: false,
        switch: None,
    }
}

/// The cell that turns `order` around.
pub(in crate::nav) fn direction_cell(order: Order) -> Cell {
    let (label, value) = (language::string(Label::ViewOrder), direction_label(order.is_descending).to_string());
    Cell { label, value, is_enabled: true, is_current: false, opens_more: false, switch: None }
}

/// A cell that turns a column on and off.
pub(in crate::nav) fn switch_cell(label: Label, is_on: bool) -> Cell {
    let (label, switch) = (language::string(label), Some(Switch { is_on, default: None }));
    Cell { label, value: String::new(), is_enabled: true, is_current: false, opens_more: false, switch }
}

/// Applies `choice`; true when the folder must be listed again.
fn choose(layout: &mut Layout, choice: Choice) -> bool {
    match choice {
        Choice::Sort(key) => layout.order = by_key(layout.order, key),
        Choice::Direction => layout.order = layout.order.reversed(),
        Choice::Sizes => layout.has_sizes = !layout.has_sizes,
        Choice::Dates => layout.has_dates = !layout.has_dates,
        Choice::Hidden => layout.has_hidden = !layout.has_hidden,
    }
    choice == Choice::Hidden
}

fn cell(layout: Layout, choice: Choice) -> Cell {
    match choice {
        Choice::Sort(key) => key_cell(layout.order, key, key_label(key)),
        Choice::Direction => direction_cell(layout.order),
        Choice::Sizes => switch_cell(Label::ViewSizeColumn, layout.has_sizes),
        Choice::Dates => switch_cell(Label::ViewDateColumn, layout.has_dates),
        Choice::Hidden => switch_cell(Label::ViewHiddenItems, layout.has_hidden),
    }
}

impl State {
    /// A or a tap applies a cell; B goes back.
    pub(super) fn view_input(&mut self, keys: &Keys, cursor: usize, from: Origin) {
        if keys.is_pressed(Key::B) {
            self.page = from.page();
            return;
        }
        let cursor = actions::step(cursor, CHOICES.len(), 1, keys.up_down, 0);
        let tapped = keys.row.filter(|i| *i < CHOICES.len());
        let chosen = tapped.or(keys.is_pressed(Key::A).then_some(cursor));
        self.page = Page::View { cursor: chosen.unwrap_or(cursor), from };
        match chosen.map(|i| CHOICES[i]) {
            Some(choice) if choose(&mut self.layout, choice) => self.is_stale = true,
            Some(_) => self.resort(),
            None => {}
        }
    }

    pub(super) fn view_bottom(&self, cursor: usize) -> Bottom {
        let cells = CHOICES.iter().map(|choice| cell(self.layout, *choice)).collect();
        Bottom::Grid(Grid {
            title: language::string(Label::HeadView),
            note: language::string(Label::ViewNote),
            columns: 1,
            cells,
            cursor,
        })
    }
}
