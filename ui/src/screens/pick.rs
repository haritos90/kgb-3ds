//! A prompt answered by the row the pad is on.

use super::bar;
use super::button::{self, Button, CHOICE_HEIGHT};
use super::choose::{self, Mark, NAME_HEIGHT, PROMPT_MIDDLE, ROW_GAP, ROW_HEIGHT, TITLE_HEIGHT};
use super::parts::{Rect, rect};
use super::prompt::{ALL_ROWS, Flowed, LINE_LEFT, LINE_PITCH, draw_flowed, flow};
use super::rows::Rows;
use super::sheet;
use super::writing::{below, clip};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::model::{Line, Prompt, Touch};
use crate::text::Text;

const PAD: i32 = sheet::CHOICES_CRAMPED.pad;
const TALL_HEIGHT: i32 = sheet::PROMPT_BOTTOM - sheet::PROMPT_TOP_LEAST;
/// Rows shown together, and the rows of text under them.
const MOST_ROWS: usize = 3;
const LINE_ROWS: [i32; MOST_ROWS] = [4, 3, 2];
/// Blocks a gap parts: title, name, rows, lines, buttons.
const GAPS: i32 = 4;
/// The scroll thumb, in the card's padding.
const THUMB_WIDTH: i32 = 3;

struct Layout<'a> {
    card: Rect,
    gap: i32,
    /// The rows in view, of which `first` is the topmost.
    rows: Rows,
    first: usize,
    lines: i32,
    flowed: Flowed,
    pads: Vec<Button<'a>>,
}

pub(super) fn is_wanted(prompt: &Prompt) -> bool {
    !prompt.picks().is_empty()
}

/// Rows of text under `choices` rows.
fn line_rows(choices: usize) -> i32 {
    LINE_ROWS[choices.clamp(1, MOST_ROWS) - 1]
}

/// The leading `lines` that fit under `choices` rows.
pub fn pick_lines(choices: usize, mut lines: Vec<Line>) -> Vec<Line> {
    while lines.len() > 1 && flow(&lines, ALL_ROWS).rows() > line_rows(choices) {
        lines.pop();
    }
    lines
}

fn layout(prompt: &Prompt) -> Layout<'_> {
    let total = prompt.picks().len();
    let shown = total.min(MOST_ROWS);
    let flowed = flow(&prompt.lines, line_rows(total));
    let rows_high = shown as i32 * (ROW_HEIGHT + ROW_GAP) - ROW_GAP;
    let fixed = 2 * PAD + TITLE_HEIGHT + NAME_HEIGHT + rows_high + CHOICE_HEIGHT;
    let gap = (TALL_HEIGHT - fixed - line_rows(total) * LINE_PITCH) / GAPS;
    // A lone row's card may shrink: no pad moves it.
    let text_rows = if total > 1 { line_rows(total) } else { flowed.rows() };
    let high = fixed + text_rows * LINE_PITCH + GAPS * gap;
    let top = (PROMPT_MIDDLE - high / 2).min(sheet::PROMPT_BOTTOM - high).max(sheet::PROMPT_TOP_LEAST);
    let card = rect(sheet::LEFT, top, sheet::WIDTH, high);
    let (x, w) = (card.x + PAD, card.w - 2 * PAD);
    let rows_y = top + PAD + TITLE_HEIGHT + gap + NAME_HEIGHT + gap;
    let rows = Rows { x, top: rows_y, h: ROW_HEIGHT, gap: ROW_GAP, shown, w };
    let first = prompt.cursor.saturating_sub(shown / 2).min(total - shown);
    let pads = choose::pads(choose::buttons(prompt), x, w, card.bottom() - PAD - CHOICE_HEIGHT);
    Layout { card, gap, rows, first, lines: rows_y + rows_high + gap, flowed, pads }
}

pub(super) fn card(prompt: &Prompt) -> Rect {
    layout(prompt).card
}

pub(super) fn draw(canvas: &mut Canvas, prompt: &Prompt) {
    let layout = layout(prompt);
    let Layout { card, gap, rows, first, .. } = layout;
    sheet::card(canvas, card);
    let (x, room, top) = (card.x + PAD, card.w - 2 * PAD, card.y + PAD);
    canvas.text(Text::Title, x, below(Text::Title, top), &clip(Text::Title, &prompt.title, room, Cut::End));
    let name = clip(Text::Body, &prompt.name, room, Cut::Middle);
    canvas.text(Text::Body, x, below(Text::Body, top + TITLE_HEIGHT + gap), &name);
    for (at, choice) in prompt.picks().iter().enumerate().skip(first).take(rows.shown) {
        choose::row(canvas, rows.row(at - first, 0), (choice, Mark::Pick), at == prompt.cursor);
    }
    let area = rows.area();
    let track = rect(area.right() + (PAD - THUMB_WIDTH) / 2, area.y, THUMB_WIDTH, area.h);
    let total = prompt.picks().len();
    let end = total.saturating_sub(rows.shown) as i64;
    bar::card_thumb(canvas, track, (rows.shown, total), (first as i64, end));
    draw_flowed(canvas, &layout.flowed, (x - LINE_LEFT, layout.lines));
    button::draw_all(canvas, &layout.pads);
}

/// A tapped row counts from the first of all.
pub(super) fn hit(prompt: &Prompt, x: i32, y: i32) -> Option<Touch> {
    let Layout { rows, first, pads, .. } = layout(prompt);
    let tapped = || (0..rows.shown).find(|at| rows.row(*at, 0).has(x, y)).map(|at| Touch::Row(first + at));
    button::hit(&pads, x, y).or_else(tapped)
}
