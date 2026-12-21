//! The View page: order within each section, and columns.

use server::config::{Columns, SortKey, View};
use ui::Label;
use ui::model::{Bottom, Grid, Key};

use super::{Origin, Page, State};
use crate::language;
use crate::nav::files::view::{self, by_key, direction_cell, key_cell, switch_cell};
use crate::nav::{Keys, RowCursor};

/// A list column that View turns on and off.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Parts,
    Regions,
    Versions,
    Sizes,
}

impl Column {
    fn label(self) -> Label {
        match self {
            Column::Parts => Label::ViewPartsColumn,
            Column::Regions => Label::ViewRegionColumn,
            Column::Versions => Label::ViewVersionColumn,
            Column::Sizes => Label::ViewSizeColumn,
        }
    }

    /// The setting that shows this column.
    fn shown(self, columns: &mut Columns) -> &mut bool {
        match self {
            Column::Parts => &mut columns.has_parts,
            Column::Regions => &mut columns.has_regions,
            Column::Versions => &mut columns.has_versions,
            Column::Sizes => &mut columns.has_sizes,
        }
    }
}

/// A sort key's name; titles date by install or update.
fn key_label(key: SortKey) -> &'static str {
    match key {
        SortKey::Date => language::text(Label::ViewKeyInstallDate),
        SortKey::Name | SortKey::Size => view::key_label(key),
    }
}

/// One cell of the View page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Sort(SortKey),
    Direction,
    Column(Column),
}

const CHOICES: [Choice; 8] = [
    Choice::Sort(SortKey::Name),
    Choice::Sort(SortKey::Date),
    Choice::Sort(SortKey::Size),
    Choice::Direction,
    Choice::Column(Column::Parts),
    Choice::Column(Column::Regions),
    Choice::Column(Column::Versions),
    Choice::Column(Column::Sizes),
];

impl State {
    /// Opens the page on its first cell.
    pub(super) fn open_view(&mut self, from: Origin) {
        self.page = Page::View { at: RowCursor::default(), from };
    }

    /// A or a tap applies a cell; B goes back.
    pub(super) fn view_input(&mut self, keys: &Keys, mut at: RowCursor, from: Origin) {
        if keys.is_pressed(Key::B) {
            self.page = from.page();
            return;
        }
        let total = CHOICES.len();
        at.step(keys.up_down, total, total);
        let tapped = keys.row.filter(|i| *i < total);
        let chosen = tapped.or(keys.is_pressed(Key::A).then_some(at.cursor()));
        if let Some(chosen) = chosen {
            at.jump(chosen, total, total);
        }
        self.page = Page::View { at, from };
        let order = &mut self.view.order;
        match chosen.map(|i| CHOICES[i]) {
            Some(Choice::Sort(key)) => *order = by_key(*order, key),
            Some(Choice::Direction) => *order = order.reversed(),
            Some(Choice::Column(column)) => {
                let shown = column.shown(&mut self.view.columns);
                *shown = !*shown;
            }
            None => {}
        }
    }

    pub(super) fn view_bottom(&self, at: RowCursor) -> Bottom {
        let View { order, mut columns, .. } = self.view;
        let mut cell = |choice: &Choice| match choice {
            Choice::Sort(key) => key_cell(order, *key, key_label(*key)),
            Choice::Direction => direction_cell(order),
            Choice::Column(column) => switch_cell(column.label(), *column.shown(&mut columns)),
        };
        Bottom::Grid(Grid {
            title: language::string(Label::HeadView),
            note: language::string(Label::ViewSectionsStay),
            columns: 1,
            cells: CHOICES.iter().map(&mut cell).collect(),
            cursor: at.cursor(),
        })
    }
}
