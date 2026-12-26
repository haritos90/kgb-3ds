//! Choices: actions in two columns, a list in one.

use super::header::Header;
use super::measure::{BODY_TOP, CARD_WIDTH, HAIR_GAP, HAIRLINE, MARGIN, MARK_SIDE, ROW_RADIUS, TEXT_GAP, TIGHT_GAP};
use super::page::{Page, Shape};
use super::parts::Rect;
use super::rows::Rows;
use super::select::{self, Ring};
use super::writing::{middle_baseline, put, put_right, squeeze, text_within};
use super::{ink, switch};
use crate::canvas::{Canvas, mix};
use crate::lang::{Language, Locale};
use crate::model::{Cell, Grid, Touch};
use crate::palette::Palette;
use crate::text::Text;

/// Cells shown: eight rows of two, nine of one.
const WIDE_CELLS: usize = 16;
const TALL_CELLS: usize = 9;
const TOP: i32 = BODY_TOP;
/// Height the cells share, down to the tabs.
const ROOM: i32 = 166;
const ROW_GAP: i32 = HAIR_GAP;
const COLUMN_GAP: i32 = TIGHT_GAP;
const CELL_PAD: i32 = 8;
/// The tallest cells, two to a row or one.
const WIDE_CELL_MOST: i32 = 22;
const TALL_CELL_MOST: i32 = 36;
/// The widest a one-column cell's value is drawn.
pub(super) const VALUE_ROOM: i32 = 140;
/// The arrow's box, and the room it takes.
const ARROW_SIDE: i32 = MARK_SIDE;
const ARROW_LEFT: i32 = 8;
const ARROW_ROOM: i32 = 10;
/// Gap between a radio mark and its label.
const MARK_GAP: i32 = 10;

/// Where each shown cell sits; drawing and taps share it.
fn places(grid: &Grid) -> Vec<Rect> {
    let (columns, cells, most) =
        if grid.columns >= 2 { (2, WIDE_CELLS, WIDE_CELL_MOST) } else { (1, TALL_CELLS, TALL_CELL_MOST) };
    let shown = grid.cells.len().min(cells);
    let lines = shown.div_ceil(columns);
    let rows = Rows { x: MARGIN, top: TOP, h: row_height(lines, most), gap: ROW_GAP, shown: lines, w: CARD_WIDTH };
    (0..shown).map(|i| rows.cell(i, columns, COLUMN_GAP)).collect()
}

/// A row's height when `rows` share the room.
fn row_height(rows: usize, most: i32) -> i32 {
    let rows = rows.max(1) as i32;
    ((ROOM - ROW_GAP * (rows - 1)) / rows).min(most)
}

/// A choice's colours: its face, text and quiet text.
fn colours(colors: &Palette, cell: &Cell, is_at_cursor: bool) -> (u32, u32, u32) {
    let fill = if is_at_cursor { colors.selected_row } else { colors.panel };
    if cell.is_enabled {
        (fill, colors.text, colors.muted_text)
    } else {
        let fade = |color: u32| mix(colors.surface, color, colors.disabled_choice_share);
        (fade(fill), fade(colors.muted_text), fade(colors.muted_text))
    }
}

/// Draws the arrow; returns where the value may end.
fn more(canvas: &mut Canvas, rect: Rect, right: i32, ink: u32) -> i32 {
    ink::icon(canvas, ink::NEXT, right - ARROW_LEFT, rect.y + (rect.h - ARROW_SIDE) / 2, ARROW_SIDE, ink);
    right - ARROW_ROOM
}

fn cell(canvas: &mut Canvas, rect: Rect, is_one_column: bool, cell: &Cell, is_at_cursor: bool) {
    let (fill, ink, quiet) = colours(canvas.palette, cell, is_at_cursor);
    let ring = Ring { width: HAIRLINE, is_on: is_at_cursor };
    select::target(canvas, (rect, ROW_RADIUS), (ring, fill), cell.is_enabled, |canvas, _| {
        let inside = |canvas: &mut Canvas| cell_inside(canvas, (rect, is_one_column), cell, (ink, quiet));
        if is_at_cursor { canvas.selected(inside) } else { inside(canvas) }
    });
}

/// A cell's mark or switch, label and value.
fn cell_inside(canvas: &mut Canvas, (rect, is_one_column): (Rect, bool), cell: &Cell, (ink, quiet): (u32, u32)) {
    let colors = canvas.palette;
    let mut left = rect.x + CELL_PAD;
    let right = rect.right() - CELL_PAD;
    if is_one_column {
        if cell.value.is_empty() && cell.switch.is_none() && !cell.opens_more {
            ink::radio(
                canvas,
                left,
                rect.y + (rect.h - MARK_SIDE) / 2,
                cell.is_current,
                if cell.is_current { colors.accent } else { quiet },
            );
        }
        left += MARK_SIDE + MARK_GAP;
        if let Some(switch) = cell.switch {
            let track = switch::track(rect, right);
            let fade = |color: u32| {
                if cell.is_enabled { color } else { mix(colors.surface, color, colors.disabled_choice_share) }
            };
            switch::draw(canvas, track, switch.is_on, fade);
            switch::label(
                canvas,
                (left, middle_baseline(Text::Body, rect.y, rect.h), track.x - TEXT_GAP),
                (&cell.label, None),
                switch.default,
                (ink, quiet),
            );
            return;
        }
        let right = if cell.opens_more { more(canvas, rect, right, quiet) } else { right };
        let value = Text::Compact.inked(if cell.is_enabled { colors.accent } else { quiet });
        let end =
            put_right(canvas, value, right, middle_baseline(value, rect.y, rect.h), VALUE_ROOM, &cell.value) - TEXT_GAP;
        put(canvas, Text::Body.inked(ink), left, middle_baseline(Text::Body, rect.y, rect.h), end - left, &cell.label);
        return;
    }
    let right = if cell.opens_more { more(canvas, rect, right, quiet) } else { right };
    let (label, room) = (Text::Body.width(&cell.label), right - left - TEXT_GAP);
    // The value shrinks before either is cut.
    let value = text_within(&cell.value, room - label, Text::Detail, Text::Tiny);
    let mut widths = [label, value.width(&cell.value)];
    squeeze(&mut widths, room);
    put(canvas, Text::Body.inked(ink), left, middle_baseline(Text::Body, rect.y, rect.h), widths[0], &cell.label);
    put_right(canvas, value.inked(quiet), right, middle_baseline(value, rect.y, rect.h), widths[1], &cell.value);
}

impl Page for Grid {
    fn shape(&self, _: Locale) -> Shape<'_> {
        Shape::new(Header::new(&self.title, &self.note).back(true), Vec::new())
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        let one = self.columns < 2;
        for (i, (rect, item)) in places(self).into_iter().zip(&self.cells).enumerate() {
            cell(canvas, rect, one, item, i == self.cursor);
        }
    }

    fn touch(&self, _: Language, x: i32, y: i32) -> Option<Touch> {
        let found = places(self).iter().position(|rect| rect.has(x, y))?;
        self.cells[found].is_enabled.then_some(Touch::Row(found))
    }
}
