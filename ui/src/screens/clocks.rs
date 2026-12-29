//! Debug: the clocks' readings and the sheets that change them.

use super::button::{self, Button, EDITOR_HEIGHT, Look, Tint};
use super::card::fact_card;
use super::ink;
use super::measure::{BUTTON_GAP, BUTTON_RADIUS, NARROW_GAP};
use super::parts::{Rect, rect};
use super::select::{self, Ring};
use super::sheet::{self, Spacing};
use super::writing::{below, clip, middle_baseline, put_mid, put_right, text_within};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::model::{Key, Readings, Sheet, SheetButton, Step, Touch};
use crate::text::Text;

/// The card's left edge and width.
const CARD: Rect = rect(sheet::LEFT, 0, sheet::WIDTH, 0);
/// Between the last row and the buttons.
const SECTION_GAP: i32 = 4;
const PAD_X: i32 = sheet::PADDING;
const TITLE_HEIGHT: i32 = 18;
const ROW_HEIGHT: i32 = 16;
const BUTTON_HEIGHT: i32 = EDITOR_HEIGHT;
const NOTE_GAP: i32 = 6;
/// What a line's label keeps when its value is wide.
const LABEL_LEAST: i32 = 48;
const FIELD_WIDTH: i32 = 40;
const FIELD_PAD: i32 = 12;
const FIELD_GAP: i32 = 8;
const ARROW_HEIGHT: i32 = 16;
const BOX_HEIGHT: i32 = 28;
/// Between an arrow, its box and the unit.
const COLUMN_GAP: i32 = NARROW_GAP;
const UNIT_HEIGHT: i32 = 12;
/// The ring around the field being changed.
const OUTLINE: i32 = 2;

pub(super) fn readings(canvas: &mut Canvas, readings: &Readings) {
    let colors = canvas.palette;
    let rows = readings.rows.iter().map(|fact| (fact.label.as_str(), fact.value.as_str(), colors.tone(fact.tone)));
    fact_card(canvas, &readings.title, rows, Cut::End);
}

/// One field's arrows, box and unit.
struct Column {
    up: Rect,
    field: Rect,
    down: Rect,
    unit: i32,
}

struct Layout<'a> {
    card: Rect,
    pad: i32,
    columns: Vec<Column>,
    /// Top of the first label and value line.
    rows: i32,
    buttons: Vec<Button<'a>>,
}

impl Column {
    /// Where a tap steps or picks this field.
    fn hit(&self, at: usize, x: i32, y: i32) -> Option<Touch> {
        let (left, right) = (self.field.x - FIELD_GAP / 2, self.field.right() + FIELD_GAP / 2);
        if x < left || x >= right {
            return None;
        }
        let step = |by: i32| Some(Touch::Step(Step { at, by }));
        match y {
            _ if y >= self.up.y - COLUMN_GAP && y < self.field.y => step(1),
            _ if y >= self.field.y && y < self.field.y + self.field.h => Some(Touch::Row(at)),
            _ if y >= self.down.y - COLUMN_GAP && y < self.unit + UNIT_HEIGHT => step(-1),
            _ => None,
        }
    }
}

#[optimize(size)]
fn columns(sheet: &Sheet, top: i32) -> Vec<Column> {
    let widths: Vec<i32> =
        sheet.fields.iter().map(|field| (Text::Title.width(&field.value) + FIELD_PAD).max(FIELD_WIDTH)).collect();
    let total = widths.iter().sum::<i32>() + FIELD_GAP * (widths.len() as i32 - 1).max(0);
    let mut x = CARD.x + (CARD.w - total) / 2;
    let field_y = top + ARROW_HEIGHT + COLUMN_GAP;
    let down_y = field_y + BOX_HEIGHT + COLUMN_GAP;
    let place = |w: &i32| {
        let column = Column {
            up: rect(x, top, *w, ARROW_HEIGHT),
            field: rect(x, field_y, *w, BOX_HEIGHT),
            down: rect(x, down_y, *w, ARROW_HEIGHT),
            unit: down_y + ARROW_HEIGHT + COLUMN_GAP,
        };
        x += w + FIELD_GAP;
        column
    };
    widths.iter().map(place).collect()
}

/// Room for `n` buttons sharing a line at `y`.
#[optimize(size)]
fn shares(n: usize, y: i32) -> Vec<Rect> {
    let (room, n) = (CARD.w - 2 * PAD_X, n.max(1) as i32);
    let (width, spare) = ((room - BUTTON_GAP * (n - 1)) / n, (room - BUTTON_GAP * (n - 1)) % n);
    let mut x = CARD.x + PAD_X;
    let place = |index: i32| {
        let w = width + i32::from(index < spare);
        x += w + BUTTON_GAP;
        rect(x - w - BUTTON_GAP, y, w, BUTTON_HEIGHT)
    };
    (0..n).map(place).collect()
}

/// Lines of buttons, the last one at the bottom.
#[optimize(size)]
fn buttons<'a>(sheet: &'a Sheet, card: Rect, pad: i32) -> Vec<Button<'a>> {
    let lines = sheet.buttons.len() as i32;
    let first = card.bottom() - pad - lines * BUTTON_HEIGHT - (lines - 1).max(0) * BUTTON_GAP;
    let pitch = BUTTON_HEIGHT + BUTTON_GAP;
    // Buttons with notes keep their labels at the left.
    let is_listed = sheet.buttons.iter().flatten().any(|sheet_button| !sheet_button.note.is_empty());
    let place = |(rect, sheet_button): (Rect, &'a SheetButton)| {
        let tint = if sheet_button.is_primary { Tint::Primary } else { Tint::Quiet };
        let look = if is_listed { Look::Listed(tint, &sheet_button.note) } else { Look::Wide(tint) };
        Button::new(sheet_button.key, sheet_button.label.as_str(), look, rect)
    };
    let mut out = Vec::new();
    for (i, line) in sheet.buttons.iter().enumerate() {
        for (area, sheet_button) in shares(line.len(), first + i as i32 * pitch).into_iter().zip(line) {
            out.push(place((area, sheet_button)));
        }
    }
    out
}

/// The card height: title, fields, rows, buttons, padding.
fn card_height(sheet: &Sheet, Spacing { pad, gap }: Spacing) -> i32 {
    let span = 3 * COLUMN_GAP + 2 * ARROW_HEIGHT + BOX_HEIGHT + UNIT_HEIGHT;
    let fields = if sheet.fields.is_empty() { 0 } else { span + gap };
    let (rows, lines) = (sheet.rows.len() as i32, sheet.buttons.len() as i32);
    let rows = if rows == 0 { 0 } else { rows * ROW_HEIGHT + (rows - 1) * BUTTON_GAP + SECTION_GAP };
    let buttons = lines * BUTTON_HEIGHT + (lines - 1).max(0) * BUTTON_GAP;
    2 * pad + TITLE_HEIGHT + gap + fields + rows + buttons
}

#[optimize(size)]
fn layout(sheet: &Sheet) -> Layout<'_> {
    // Plain, or tight around fields.
    let spacing = if sheet.fields.is_empty() { sheet::CLOCKS } else { sheet::CLOCKS_TIGHT };
    let Spacing { pad, gap } = spacing;
    let height = card_height(sheet, spacing);
    let card = sheet::centred(height, 0);
    let fields_top = card.y + pad + TITLE_HEIGHT + gap;
    let columns = if sheet.fields.is_empty() { Vec::new() } else { columns(sheet, fields_top) };
    let rows = columns.last().map_or(fields_top, |column| column.unit + UNIT_HEIGHT + gap);
    Layout { card, pad, columns, rows, buttons: buttons(sheet, card, pad) }
}

#[optimize(size)]
fn draw_column(canvas: &mut Canvas, column: &Column, value: &str, unit: &str, is_current: bool) {
    let colors = canvas.palette;
    // The pad steps the current field alone.
    canvas.covered(!is_current, |canvas| {
        for (key, area, shape) in [(Key::Up, column.up, ink::UP), (Key::Down, column.down, ink::DOWN)] {
            button::draw(canvas, &Button::new(key, "", Look::Step(shape), area));
        }
    });
    let field = column.field;
    let ring = Ring { width: OUTLINE, is_on: is_current };
    let (outer, radius) = ring.around(field, BUTTON_RADIUS);
    select::face(canvas, outer, radius, ring, colors.panel);
    put_mid(canvas, Text::Title, field, value);
    put_mid(canvas, Text::Caption, rect(field.x, column.unit, field.w, UNIT_HEIGHT), unit);
}

#[optimize(size)]
pub(super) fn sheet(canvas: &mut Canvas, sheet: &Sheet) {
    let colors = canvas.palette;
    let layout = layout(sheet);
    let card = layout.card;
    sheet::card(canvas, card);

    let (left, room) = (card.x + PAD_X, card.w - 2 * PAD_X);
    canvas.text(
        Text::Title,
        left,
        below(Text::Title, card.y + layout.pad),
        &clip(Text::Title, &sheet.title, room, Cut::End),
    );
    for (i, (column, field)) in layout.columns.iter().zip(&sheet.fields).enumerate() {
        draw_column(canvas, column, &field.value, &field.unit, i == sheet.field);
    }
    for (i, fact) in sheet.rows.iter().enumerate() {
        let y = layout.rows + i as i32 * (ROW_HEIGHT + BUTTON_GAP);
        let (ink, most) = (colors.tone(fact.tone), room - NOTE_GAP - LABEL_LEAST);
        let text =
            text_within(&fact.value, room - NOTE_GAP - Text::Caption.width(&fact.label), Text::Value, Text::Compact);
        let start = put_right(
            canvas,
            text.inked(ink),
            left + room,
            middle_baseline(Text::Value, y, ROW_HEIGHT),
            most,
            &fact.value,
        );
        let label = clip(Text::Caption, &fact.label, start - NOTE_GAP - left, Cut::End);
        canvas.text(Text::Caption, left, middle_baseline(Text::Caption, y, ROW_HEIGHT), &label);
    }
    button::draw_all(canvas, &layout.buttons);
}

/// A button, an arrow or a field; nothing else answers.
pub(super) fn sheet_hit(sheet: &Sheet, x: i32, y: i32) -> Option<Touch> {
    let layout = layout(sheet);
    let pressed = button::hit(&layout.buttons, x, y);
    pressed.or_else(|| layout.columns.iter().enumerate().find_map(|(i, column)| column.hit(i, x, y)))
}
