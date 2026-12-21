//! A row's values in a card over the page.

use super::button::{self, Button, HEADER_BUTTON_HEIGHT};
use super::header::BACK_WIDTH;
use super::ink;
use super::measure::{HAIR_GAP, MARK_SIDE, TEXT_GAP};
use super::parts::{Rect, rect};
use super::rows::{Rows, Scroller};
use super::select::{self, Lit};
use super::sheet;
use super::writing::{below, clip, middle_baseline};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Label;
use crate::model::{Picker, Touch, Window};
use crate::text::Text;

/// Values shown at once; longer lists scroll.
pub const PICKER_ROWS: usize = 6;
const PADDING: i32 = sheet::VALUES_PADDING;
const HEAD_HEIGHT: i32 = 28;
const ROW_HEIGHT: i32 = 22;
const ROW_GAP: i32 = HAIR_GAP;
const ROW_INSET: i32 = 6;
const TEXT_INSET: i32 = 8;
/// The back button sits a little above the padding.
const BACK_RISE: i32 = 2;

/// How the values scroll.
pub const PICKER_WINDOW: Window = Window { rows: PICKER_ROWS, pitch: ROW_HEIGHT };

fn card(picker: &Picker) -> Rect {
    let rows = picker.options.len().min(PICKER_ROWS) as i32;
    let height = 2 * PADDING + HEAD_HEIGHT + ROW_HEIGHT * rows;
    sheet::centred(height, PADDING)
}

/// The value rows of `card`, before a bar narrows them.
fn rows(card: Rect, picker: &Picker) -> Rows {
    Rows {
        x: card.x + ROW_INSET,
        top: card.y + PADDING + HEAD_HEIGHT,
        h: ROW_HEIGHT - ROW_GAP,
        gap: ROW_GAP,
        shown: picker.options.len().min(PICKER_ROWS),
        w: card.w - 2 * ROW_INSET,
    }
}

fn back_button(card: Rect) -> Button<'static> {
    let area =
        rect(card.right() - PADDING - BACK_WIDTH, card.y + PADDING - BACK_RISE, BACK_WIDTH, HEADER_BUTTON_HEIGHT);
    Button::back(area)
}

/// The values, when more than fit.
pub(super) fn scroller(picker: &Picker) -> Option<Scroller> {
    rows(card(picker), picker).scroller(picker.offset, picker.options.len())
}

pub(super) fn draw(canvas: &mut Canvas, picker: &Picker) {
    let rect = card(picker);
    sheet::card(canvas, rect);
    let room = rect.w - 2 * (PADDING + ROW_INSET) - BACK_WIDTH;
    canvas.text(
        Text::Title,
        rect.x + PADDING + ROW_INSET,
        below(Text::Title, rect.y + PADDING),
        &clip(Text::Title, &picker.title, room, Cut::End),
    );
    button::draw(canvas, &back_button(rect));
    options_in(canvas, picker);
}

/// Paints over the values alone, as a scroll moves them.
pub(super) fn redraw_rows(canvas: &mut Canvas, picker: &Picker) {
    let rect = rows(card(picker), picker).region();
    canvas.rect(rect.x, rect.y, rect.w, rect.h, canvas.palette.sheet);
    options_in(canvas, picker);
}

/// The bar and the values, part rows clipped.
fn options_in(canvas: &mut Canvas, picker: &Picker) {
    let total = picker.options.len();
    let full = rows(card(picker), picker);
    if let Some(bar) = full.scroller(picker.offset, total) {
        bar.draw(canvas);
    }
    let list = full.for_total(total);
    let (area, window) = (list.area(), list.window());
    let touched = window.touched(picker.offset, total);
    canvas.clipped(area.x, area.y, area.w, area.h, |canvas| {
        for i in touched.clone() {
            option(canvas, picker, list.row(i - touched.start, window.shift(picker.offset)), i);
        }
    });
}

/// Value `i` in `line`, its mark and its default note.
fn option(canvas: &mut Canvas, picker: &Picker, line: Rect, i: usize) {
    let lit = (i == picker.cursor).then_some(Lit::Option);
    select::lit(canvas, (line, lit), true, |canvas| value(canvas, picker, line, i));
}

/// Value `i`'s words, mark and default note.
fn value(canvas: &mut Canvas, picker: &Picker, line: Rect, i: usize) {
    let colors = canvas.palette;
    let is_used = picker.selected == Some(i);
    let ink = if is_used { colors.accent } else { colors.text };
    if is_used {
        let x = line.right() - TEXT_INSET - MARK_SIDE;
        ink::icon(canvas, ink::CHECK, x, line.y + (line.h - MARK_SIDE) / 2, MARK_SIDE, colors.accent);
    }
    let note = (picker.default == Some(i)).then(|| canvas.label(Label::OptionDefault));
    let sample = picker.samples.get(i).and_then(Option::as_deref);
    let beside = |text: Option<&str>| text.map_or(0, |text| Text::Caption.width(text) + TEXT_GAP);
    let room = line.w - 3 * TEXT_INSET - MARK_SIDE - beside(note) - beside(sample);
    let value = clip(Text::Body, &picker.options[i], room, Cut::End);
    let end =
        canvas.text(Text::Body.inked(ink), line.x + TEXT_INSET, middle_baseline(Text::Body, line.y, line.h), &value);
    let caption = middle_baseline(Text::Caption, line.y, line.h);
    if let Some(note) = note {
        canvas.text(Text::Caption, end + TEXT_GAP, caption, note);
    }
    if let Some(sample) = sample {
        canvas.text_right(Text::Caption, line.right() - 2 * TEXT_INSET - MARK_SIDE, caption, sample);
    }
}

/// A value, or the back button.
pub(super) fn hit(picker: &Picker, x: i32, y: i32) -> Option<Touch> {
    let rect = card(picker);
    if let Some(back) = button::hit(&[back_button(rect)], x, y) {
        return Some(back);
    }
    let list = rows(rect, picker);
    let window = list.window();
    let below = y - list.top;
    let is_inside = (rect.x..rect.right()).contains(&x) && (0..list.shown as i32 * window.pitch).contains(&below);
    let i = window.row_at(picker.offset, below);
    (is_inside && i < picker.options.len()).then_some(Touch::Row(i))
}
