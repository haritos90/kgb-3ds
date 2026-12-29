//! The sheet that asks before something happens.

use super::button::{self, ACTION_HEIGHT, Button, Look, SPARE, Tint};
use super::card::facts_across;
use super::keycap;
use super::measure::{COLUMN_GAP, TEXT_GAP};
use super::parts::{Rect, rect};
use super::sheet;
use super::writing::{below, clip, link_row, path_ending};
use crate::canvas::{Canvas, note_dropped};
use crate::font::Cut;
use crate::lang::{Label, Language};
use crate::model::{Command, Key, Line, Prompt, Tone, Touch};
use crate::text::Text;

pub(super) const LINE_PITCH: i32 = 16;
/// Where the buttons start with and without facts.
const BUTTONS_PLAIN: i32 = 146;
const BUTTONS_FACTS: i32 = sheet::PROMPT_BOTTOM - sheet::PADDING - ACTION_HEIGHT;
/// The text column, and the gap between the two buttons.
pub(super) const ROOM: i32 = sheet::WIDTH - 2 * sheet::PADDING;
const BUTTON_GAP: i32 = COLUMN_GAP;
const TOTAL: i32 = ROOM - BUTTON_GAP;
const HALF: i32 = TOTAL / 2;
/// The card without facts; then the tops of its parts.
const PLAIN_CARD: Rect = rect(sheet::LEFT, 46, sheet::WIDTH, 148);
const NAME_TOP: i32 = 40;
const FACTS_TOP: i32 = 63;
/// Where lines start, after facts or without them.
const LINES_AFTER_FACTS: i32 = 97;
const LINES_PLAIN: i32 = FACTS_TOP;
/// Rows the plain card holds without growing.
pub(super) const PLAIN_ROWS: i32 = 2;
/// Most rows a plain card grows to hold.
pub(super) const LINE_ROWS: i32 = PLAIN_ROWS + (PLAIN_CARD.y - sheet::PROMPT_TOP_LEAST) / LINE_PITCH;
/// Most rows beside facts; the card grows upward.
const FACT_LINE_ROWS: i32 =
    (sheet::PROMPT_BOTTOM - sheet::PROMPT_TOP_LEAST - LINES_AFTER_FACTS - TEXT_GAP - ACTION_HEIGHT - sheet::PADDING)
        / LINE_PITCH;
/// Between runs of text sharing a row.
const RUN_GAP: i32 = 8;
/// Most rows of a link's address, and of its host.
const ADDRESS_ROWS: usize = 4;
const HOST_ROWS: usize = 2;
/// More rows than any prompt's lines come to.
pub(super) const ALL_ROWS: i32 = 100;

/// Where a prompt's sheet and buttons sit.
struct Frame<'a> {
    card: Rect,
    /// Cancel, then any confirm.
    buttons: Vec<Button<'a>>,
    /// Offset of the first line below the card's top.
    lines: i32,
    /// The lines, wrapped once.
    flowed: Flowed,
}

/// `text` in `style` as one or two rows of `room`.
pub(super) fn wrap(style: Text, text: &str, room: i32) -> Vec<String> {
    wrap_rows(style, text, room, 2)
}

/// `text` in up to `most` rows; the last is clipped.
#[optimize(size)]
pub(super) fn wrap_rows(style: Text, text: &str, room: i32, most: usize) -> Vec<String> {
    let (mut rows, mut rest) = (Vec::new(), text);
    while rows.len() + 1 < most {
        let fits = |end: usize| style.face().holds(&rest[..end], room);
        let space = rest.match_indices(' ').map(|(i, _)| i).take_while(|i| fits(*i)).last();
        let Some(at) = space.filter(|_| !fits(rest.len())) else { break };
        rows.push(rest[..at].to_string());
        rest = &rest[at + 1..];
    }
    rows.push(style.face().fit(rest, room, Cut::End));
    rows
}

/// Whether `most` of a question's rows hold `text`.
pub(super) fn is_whole(text: &str, most: usize) -> bool {
    wrap_rows(Text::Body, text, ROOM, most).last().is_some_and(|last| text.ends_with(last.as_str()))
}

/// Where an address's first row ends: after a `/`.
fn address_break(text: &str) -> usize {
    let ends = text.char_indices().map(|(at, letter)| at + letter.len_utf8());
    let face = Text::Body.face();
    let fitting = ends.take_while(|end| face.holds(&text[..*end], ROOM)).last().unwrap_or(text.len());
    let slash = text[..fitting].rfind('/').filter(|_| fitting < text.len());
    slash.map_or(fitting, |at| at + 1)
}

#[optimize(size)]
fn address_rows(mut text: &str) -> Vec<String> {
    let mut rows = Vec::new();
    while !text.is_empty() {
        let (row, rest) = text.split_at(address_break(text));
        rows.push(row.to_string());
        text = rest;
    }
    rows
}

/// A link's `address` whole; a long one loses its middle.
#[optimize(size)]
pub fn address_lines(address: &str) -> Vec<Line> {
    let (host, path) = address.split_at(address.find('/').unwrap_or(address.len()));
    let mut rows = if address_rows(host).len() > HOST_ROWS {
        // The end of a host tells whose it is.
        address_rows(&(path_ending(Text::Body, host, ROOM) + path))
    } else {
        address_rows(address)
    };
    if rows.len() > ADDRESS_ROWS {
        let rest = rows.split_off(ADDRESS_ROWS - 1).concat();
        rows.push(path_ending(Text::Body, &rest, ROOM));
    }
    rows.into_iter().map(|row| Line::link(row, "")).collect()
}

/// `text` as one row, or two of about equal width.
#[optimize(size)]
pub(super) fn balanced(style: Text, text: &str, room: i32) -> Vec<String> {
    let face = style.face();
    if face.holds(text, room) {
        return vec![text.to_string()];
    }
    let apart = |at: usize| (style.width(&text[..at]) - style.width(&text[at + 1..])).abs();
    let spaces = text.match_indices(' ').map(|(i, _)| i).filter(|i| face.holds(&text[..*i], room));
    match spaces.min_by_key(|i| apart(*i)) {
        Some(at) => vec![text[..at].to_string(), face.fit(&text[at + 1..], room, Cut::End)],
        None => vec![face.fit(text, room, Cut::End)],
    }
}

/// Where wrapped lines start.
pub(super) const LINE_LEFT: i32 = sheet::LEFT + sheet::PADDING;

/// A piece of a wrapped line, where its pen starts.
pub(super) struct Run {
    pub x: i32,
    pub row: i32,
    pub text: String,
    pub tone: Tone,
}

/// Lines in rows, and those left out.
pub(super) struct Flowed {
    pub runs: Vec<Run>,
    pub left_out: Vec<String>,
}

/// Text filling a row, then the next, up to `rows`.
#[optimize(size)]
pub(super) fn flow(lines: &[Line], rows: i32) -> Flowed {
    let (mut x, mut row) = (LINE_LEFT, 0);
    let mut flowed = Flowed { runs: Vec::new(), left_out: Vec::new() };
    for Line { text, tone, is_alone, host, is_path, .. } in lines {
        let wrapped = |row: i32| match host {
            Some(host) => vec![link_row(Text::Body, host, text, ROOM)],
            None if *is_path => vec![path_ending(Text::Body, text, ROOM)],
            None => wrap_rows(Text::Body, text, ROOM, usize::try_from(rows - row).unwrap_or(0)),
        };
        let mut parts = wrapped(row);
        let is_beside = |text: &str| Text::Body.face().holds(text, LINE_LEFT + ROOM - x);
        if x > LINE_LEFT && (*is_alone || parts.len() > 1 || !is_beside(&parts[0])) {
            (x, row) = (LINE_LEFT, row + 1);
            parts = wrapped(row);
        }
        if row >= rows {
            flowed.left_out.push(text.clone());
            continue;
        }
        let (w, used) = (Text::Body.width(&parts[0]), parts.len() as i32);
        if used > 1 || *is_alone {
            let run = |(text, row): (String, i32)| Run { x: LINE_LEFT, row, text, tone: *tone };
            flowed.runs.extend(parts.into_iter().zip(row..).map(run));
            (x, row) = (LINE_LEFT, row + used);
        } else {
            flowed.runs.extend(parts.into_iter().map(|text| Run { x, row, text, tone: *tone }));
            x += w + RUN_GAP;
        }
    }
    flowed
}

/// The leading `lines` that the tallest sheet holds.
pub fn sheet_lines(lines: Vec<Line>, language: Language) -> Vec<Line> {
    leading(lines, super::choose::ROOMY_ROWS, language)
}

/// What `most` rows hold; a cut says so.
#[optimize(size)]
pub(super) fn leading(mut lines: Vec<Line>, most: i32, language: Language) -> Vec<Line> {
    if flow(&lines, ALL_ROWS).rows() <= most {
        return lines;
    }
    let room = most - 1;
    // The first line stays, with those bound to it.
    let least = 1 + lines.iter().skip(1).take_while(|line| line.is_bound).count();
    while lines.len() > least && flow(&lines, ALL_ROWS).rows() > room {
        while lines.pop().is_some_and(|last| last.is_bound) {}
    }
    // The first line may still be too long.
    let rest = lines.split_off(1);
    let left = room - flow(&rest, ALL_ROWS).rows();
    if flow(&lines, ALL_ROWS).rows() > left
        && let [Line { text, tone, .. }] = &lines[..]
    {
        let rows = wrap_rows(Text::Body, text, ROOM, usize::try_from(left).unwrap_or(0).max(1));
        lines = rows.into_iter().map(|row| Line::alone(row, *tone)).collect();
    }
    lines.extend(rest);
    lines.push(Line::alone(language.text(Label::PlanGoesOn), Tone::Muted));
    lines
}

/// Whether the plain card holds every row of `prompt`'s lines.
pub(super) fn holds(prompt: &Prompt) -> bool {
    let rows = if prompt.facts.is_empty() { LINE_ROWS } else { FACT_LINE_ROWS };
    flow(&prompt.lines, ALL_ROWS).rows() <= rows
}

impl Flowed {
    /// Rows the runs fill.
    pub(super) fn rows(&self) -> i32 {
        self.runs.last().map_or(0, |run| run.row + 1)
    }
}

/// Draws `flowed` from top `y`, moved `shift` right.
pub(super) fn draw_flowed(canvas: &mut Canvas, flowed: &Flowed, (shift, y): (i32, i32)) {
    let colors = canvas.palette;
    for Run { x, row, text, tone } in &flowed.runs {
        canvas.text(Text::Body.inked(colors.tone(*tone)), x + shift, below(Text::Body, y + row * LINE_PITCH), text);
    }
    let rows = flowed.rows();
    for text in &flowed.left_out {
        note_dropped(Text::Body.face(), LINE_LEFT + shift, below(Text::Body, y + rows * LINE_PITCH), text);
    }
}

/// Room a badge and whole label need.
fn need(key: Key, label: &str) -> i32 {
    keycap::width(key) + SPARE + Text::Value.width(label)
}

/// Cancel, and confirm grown to its label.
fn buttons(prompt: &Prompt, y: i32) -> Vec<Button<'_>> {
    let cancel = |w: i32| {
        let Command { key, label } = &prompt.cancel;
        Button::new(*key, label.as_str(), Look::Wide(Tint::Quiet), rect(LINE_LEFT, y, w, ACTION_HEIGHT))
    };
    let Some(Command { key, label }) = &prompt.confirm else { return vec![cancel(ROOM)] };
    let (own, wanted) = (need(prompt.cancel.key, &prompt.cancel.label), need(*key, label));
    let left = match (own + wanted <= TOTAL, wanted > HALF, own > HALF) {
        (true, true, _) => TOTAL - wanted,
        (true, false, true) => own,
        (false, ..) => own.min(HALF),
        _ => HALF,
    };
    let tint = if prompt.is_dangerous { Tint::Danger } else { Tint::Primary };
    let area = rect(LINE_LEFT + left + BUTTON_GAP, y, TOTAL - left, ACTION_HEIGHT);
    vec![cancel(left), Button::new(*key, label.as_str(), Look::Wide(tint), area)]
}

#[optimize(size)]
fn frame(prompt: &Prompt) -> Frame<'_> {
    let facts = !prompt.facts.is_empty();
    let y = if facts { BUTTONS_FACTS } else { BUTTONS_PLAIN };
    let buttons = buttons(prompt, y);
    let flowed = flow(&prompt.lines, if facts { FACT_LINE_ROWS } else { LINE_ROWS });
    let rows = flowed.rows();
    let card = if facts {
        let bottom = y + ACTION_HEIGHT + sheet::PADDING;
        let high = LINES_AFTER_FACTS + LINE_PITCH * rows + TEXT_GAP + ACTION_HEIGHT + sheet::PADDING;
        rect(sheet::LEFT, bottom - high, sheet::WIDTH, high)
    } else {
        let lift = LINE_PITCH * (rows - PLAIN_ROWS).max(0);
        rect(PLAIN_CARD.x, PLAIN_CARD.y - lift, PLAIN_CARD.w, PLAIN_CARD.h + lift)
    };
    Frame { card, buttons, lines: if facts { LINES_AFTER_FACTS } else { LINES_PLAIN }, flowed }
}

/// Where the prompt's card lies over the dimmed page.
pub(super) fn card(prompt: &Prompt) -> Rect {
    if super::pick::is_wanted(prompt) {
        return super::pick::card(prompt);
    }
    if super::choose::is_wanted(prompt) { super::choose::card(prompt) } else { frame(prompt).card }
}

#[optimize(size)]
pub(super) fn draw(canvas: &mut Canvas, prompt: &Prompt) {
    if super::pick::is_wanted(prompt) {
        return super::pick::draw(canvas, prompt);
    }
    if super::choose::is_wanted(prompt) {
        return super::choose::draw(canvas, prompt);
    }
    let frame = frame(prompt);
    let top = frame.card.y;
    sheet::card(canvas, frame.card);
    canvas.text(
        Text::Title,
        LINE_LEFT,
        below(Text::Title, top + sheet::PADDING),
        &clip(Text::Title, &prompt.title, ROOM, Cut::End),
    );
    canvas.text(
        Text::Body,
        LINE_LEFT,
        below(Text::Body, top + NAME_TOP),
        &clip(Text::Body, &prompt.name, ROOM, Cut::End),
    );
    facts_across(canvas, &prompt.facts, (LINE_LEFT, top + FACTS_TOP, ROOM));
    draw_flowed(canvas, &frame.flowed, (0, top + frame.lines));
    button::draw_all(canvas, &frame.buttons);
}

pub(super) fn hit(prompt: &Prompt, x: i32, y: i32) -> Option<Touch> {
    if super::pick::is_wanted(prompt) {
        return super::pick::hit(prompt, x, y);
    }
    if super::choose::is_wanted(prompt) {
        return super::choose::hit(prompt, x, y);
    }
    button::hit(&frame(prompt).buttons, x, y)
}
