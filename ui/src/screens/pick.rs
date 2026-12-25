//! A prompt answered by the row the pad is on.

use super::button::{self, Button, CHOICE_HEIGHT};
use super::choose::{self, Mark, NAME_HEIGHT, ROW_GAP, ROW_HEIGHT, TITLE_HEIGHT};
use super::parts::Rect;
use super::prompt::{ALL_ROWS, Flowed, LINE_LEFT, LINE_PITCH, draw_flowed, flow, leading};
use super::rows::Rows;
use super::sheet;
use super::writing::{below, clip};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Language;
use crate::model::{Line, Prompt, Tone, Touch};
use crate::text::Text;

const PAD: i32 = sheet::CHOICES_CRAMPED.pad;
/// Rows shown together, and the text rows under them.
const MOST_ROWS: usize = 5;
const LINE_ROWS: [i32; MOST_ROWS] = [4, 3, 3, 3, 2];
/// Blocks a gap parts: title, name, rows, lines, buttons.
const GAPS: i32 = 4;
const LEAST_GAP: i32 = 3;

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

/// Rows in view of `total`, and text rows under them.
fn room(total: usize, needed: i32) -> (usize, i32) {
    let shown = total.clamp(1, MOST_ROWS);
    let most = LINE_ROWS[shown - 1];
    // A long list scrolls anyway, so one row gives way.
    if shown == MOST_ROWS && needed > most { (shown - 1, LINE_ROWS[shown - 2]) } else { (shown, most) }
}

/// The leading `lines` that fit under `choices` rows.
pub fn pick_lines(choices: usize, lines: Vec<Line>, language: Language) -> Vec<Line> {
    let is_warned = |line: &&Line| line.is_bound || matches!(line.tone, Tone::Bad | Tone::Warn);
    let warned: Vec<Line> = lines.iter().filter(is_warned).cloned().collect();
    // Only warnings take a row's place.
    let needed = flow(&warned, ALL_ROWS).rows() + i32::from(warned.len() < lines.len());
    leading(lines, room(choices, needed).1, language)
}

/// Everything in a card but its gaps.
fn content((shown, text_rows): (usize, i32)) -> i32 {
    let fixed = 2 * PAD + TITLE_HEIGHT + NAME_HEIGHT + CHOICE_HEIGHT;
    fixed + choose::rows_high(shown) + text_rows * LINE_PITCH
}

/// The height of a card of `total` rows, any text.
fn height(total: usize) -> i32 {
    let content = content(room(total, 0));
    let tall = if content + GAPS * LEAST_GAP <= sheet::TALL_HEIGHT {
        sheet::TALL_HEIGHT
    } else {
        (content + GAPS * sheet::CHOICES_CRAMPED.gap).min(sheet::LIST_HEIGHT)
    };
    tall - (tall - content) % GAPS
}

fn layout(prompt: &Prompt) -> Layout<'_> {
    let total = prompt.picks().len();
    let (shown, text_rows) = room(total, flow(&prompt.lines, ALL_ROWS).rows());
    let flowed = flow(&prompt.lines, text_rows);
    let high = height(total);
    let gap = (high - content((shown, text_rows))) / GAPS;
    // A lone row's card may shrink: no pad moves it.
    let spare = if total > 1 { 0 } else { (text_rows - flowed.rows()) * LINE_PITCH };
    let card = sheet::prompting(high - spare);
    let (x, w) = (card.x + PAD, card.w - 2 * PAD);
    let rows_y = card.y + PAD + TITLE_HEIGHT + gap + NAME_HEIGHT + gap;
    let rows = Rows { x, top: rows_y, h: ROW_HEIGHT, gap: ROW_GAP, shown, w };
    let first = choose::first(prompt.cursor, shown, total);
    let pads = choose::pads(choose::buttons(prompt), x, w, card.bottom() - PAD - CHOICE_HEIGHT);
    Layout { card, gap, rows, first, lines: rows_y + choose::rows_high(shown) + gap, flowed, pads }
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
        let mark = if choice.key.is_some() { Mark::Pick } else { Mark::Tick };
        choose::row(canvas, rows.row(at - first, 0), (choice, mark), at == prompt.cursor);
    }
    choose::thumb(canvas, (&rows, PAD), first, prompt.picks().len());
    draw_flowed(canvas, &layout.flowed, (x - LINE_LEFT, layout.lines));
    button::draw_all(canvas, &layout.pads);
}

/// A tapped row counts from the first of all.
pub(super) fn hit(prompt: &Prompt, x: i32, y: i32) -> Option<Touch> {
    let Layout { rows, first, pads, .. } = layout(prompt);
    button::hit(&pads, x, y).or_else(|| choose::tapped(&rows, (x, y)).map(|at| Touch::Row(first + at)))
}
