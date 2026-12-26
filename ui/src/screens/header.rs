//! The touch screen's header: back, title, a note or button.

use std::borrow::Cow;

use super::button::{self, Button, HEADER_BUTTON_HEIGHT, Look, Tint};
use super::measure::{COLUMN_GAP, HEADER_BUTTON_TOP, HEADER_HEIGHT, HEADER_LEFT, HEADER_RIGHT, TEXT_GAP};
use super::parts::{Rect, rect};
use super::writing::{clip, middle_baseline, put, put_right};
use crate::canvas::{Canvas, note_shortened};
use crate::font::Cut;
use crate::model::{Key, Tone};
use crate::text::Text;

/// A header button: its padding and widest.
const BUTTON_PADDING: i32 = 16;
const BUTTON_MOST: i32 = 150;
/// The drawn back button; taps land in the larger area.
pub(super) const BACK_WIDTH: i32 = 44;
pub(super) const BACK: Rect = rect(HEADER_LEFT, HEADER_BUTTON_TOP, BACK_WIDTH, HEADER_BUTTON_HEIGHT);
pub(super) const BACK_TOUCH: Rect = rect(0, 0, 58, HEADER_HEIGHT);
/// Where a title starts beside the back button.
const TITLE_LEFT: i32 = BACK.right() + COLUMN_GAP;
/// The widest note beside such a title.
pub(super) const NOTE_ROOM: i32 = note_room(TITLE_LEFT);
/// A wrapped title's lines, and their height.
const LINES: usize = 2;
const LINE_HEIGHT: i32 = 14;

/// The widest note, its title starting at `x`.
const fn note_room(x: i32) -> i32 {
    (HEADER_RIGHT - HEADER_LEFT - x) / 2
}

/// Room for a title between the back button and `note`.
pub(super) fn title_room(note: &str) -> i32 {
    HEADER_RIGHT - Text::Caption.width(note).min(NOTE_ROOM) - COLUMN_GAP - TITLE_LEFT
}

/// How a title wider than its room shows.
#[derive(Clone, Copy)]
pub(super) enum Fit<'a> {
    /// Cut at its end, or in its middle.
    Cut(Cut),
    /// In two smaller lines, without a back button.
    Wrap,
    /// Cut before a tag in its own tone.
    Tag(&'a str, Tone),
}

/// What a header shows.
#[derive(Clone)]
pub(super) struct Header<'a> {
    title: Cow<'a, str>,
    note: Cow<'a, str>,
    has_back: bool,
    /// Without a note, the title ends by here.
    right: i32,
    fit: Fit<'a>,
    /// A wrapped title's second line, when its title fits one.
    under: Cow<'a, str>,
}

impl<'a> Header<'a> {
    /// A title cut short, and a note at right.
    pub(super) fn new(title: impl Into<Cow<'a, str>>, note: impl Into<Cow<'a, str>>) -> Header<'a> {
        let (title, note) = (title.into(), note.into());
        Header { title, note, has_back: false, right: HEADER_RIGHT, fit: Fit::Cut(Cut::End), under: Cow::Borrowed("") }
    }

    /// With the back button when `has_back`.
    pub(super) fn back(self, has_back: bool) -> Header<'a> {
        Header { has_back, ..self }
    }

    /// The title kept left of `right`, as of a button.
    pub(super) fn until(self, right: i32) -> Header<'a> {
        Header { right, ..self }
    }

    pub(super) fn fit(self, fit: Fit<'a>) -> Header<'a> {
        Header { fit, ..self }
    }

    /// With `under` beneath a title that fits one line.
    pub(super) fn under(self, under: impl Into<Cow<'a, str>>) -> Header<'a> {
        Header { under: under.into(), ..self }
    }

    pub(super) fn has_back(&self) -> bool {
        self.has_back
    }

    /// Whether a description fits under a one-line title.
    fn is_described(&self) -> bool {
        let x = if self.has_back { TITLE_LEFT } else { HEADER_LEFT };
        let note =
            if self.note.is_empty() { 0 } else { Text::Caption.width(&self.note).min(note_room(x)) + COLUMN_GAP };
        let fits = Text::Value.width(&self.title) <= self.right - note - x;
        matches!(self.fit, Fit::Wrap) && !self.under.is_empty() && fits
    }
}

/// A header button with `label`, at the right.
pub(super) fn button(key: Key, label: &str) -> Button<'_> {
    let w = (button::width(key, label) + BUTTON_PADDING).min(BUTTON_MOST);
    Button::new(key, label, Look::Wide(Tint::Plain), rect(HEADER_RIGHT - w, HEADER_BUTTON_TOP, w, HEADER_BUTTON_HEIGHT))
}

pub(super) fn draw(canvas: &mut Canvas, h: &Header) {
    let is_described = h.is_described();
    let band = if is_described { LINE_HEIGHT } else { HEADER_HEIGHT };
    let (x, right) = frame(canvas, h.right, &h.note, h.has_back, band);
    let (room, title) = (right - x, h.title.as_ref());
    let shown = match h.fit {
        Fit::Cut(cut) => clip(Text::Title, title, room, cut),
        Fit::Wrap if is_described && Text::Value.width(title) <= room => {
            return described(canvas, (x, room, h.right - x), title, &h.under);
        }
        Fit::Wrap if Text::Title.width(title) <= room => clip(Text::Title, title, room, Cut::End),
        Fit::Wrap => return lines(canvas, x, room, title),
        Fit::Tag(tag, tone) => return tagged(canvas, (x, room), title, (tag, canvas.palette.tone(tone))),
    };
    canvas.text(Text::Title, x, middle_baseline(Text::Title, 0, HEADER_HEIGHT), &shown);
}

/// The title in two smaller lines from `x`.
fn lines(canvas: &mut Canvas, x: i32, room: i32, title: &str) {
    let lines = wrapped(Text::Value, title, room, LINES);
    let top = (HEADER_HEIGHT - LINE_HEIGHT * lines.len() as i32) / 2;
    for (i, line) in lines.iter().enumerate() {
        let y = middle_baseline(Text::Value, top + LINE_HEIGHT * i as i32, LINE_HEIGHT);
        canvas.text(Text::Value, x, y, line);
    }
}

/// The title before the note, `under` beneath it.
fn described(canvas: &mut Canvas, (x, room, under_room): (i32, i32, i32), title: &str, under: &str) {
    put(canvas, Text::Value, x, middle_baseline(Text::Value, 0, LINE_HEIGHT), room, title);
    let line = wrapped(Text::Caption, under, under_room, 1).into_iter().next().unwrap_or_default();
    put(canvas, Text::Caption, x, middle_baseline(Text::Caption, LINE_HEIGHT, LINE_HEIGHT), under_room, &line);
}

/// The title cut before its tag, the tag after it.
fn tagged(canvas: &mut Canvas, (x, room): (i32, i32), title: &str, (tag, ink): (&str, u32)) {
    let room = room - TEXT_GAP - Text::Compact.width(tag);
    let shown = clip(Text::Title, title, room, Cut::End);
    canvas.text(Text::Title, x, middle_baseline(Text::Title, 0, HEADER_HEIGHT), &shown);
    let at = x + Text::Title.width(&shown) + TEXT_GAP;
    put(
        canvas,
        Text::Compact.inked(ink),
        at,
        middle_baseline(Text::Compact, 0, HEADER_HEIGHT),
        Text::Compact.width(tag),
        tag,
    );
}

/// Up to `rows` lines, the last cut at a word.
pub(super) fn wrapped(role: Text, text: &str, max: i32, rows: usize) -> Vec<String> {
    let mut lines = role.face().wrap(text, max);
    if lines.len() > rows {
        let rest = lines.split_off(rows - 1).join(" ");
        lines.push(cut_at_word(role, &rest, max));
    }
    lines.iter().map(|line| role.face().fit(line, max, Cut::End)).collect()
}

fn cut_at_word(role: Text, text: &str, max: i32) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    let cut =
        (1..words.len()).rev().map(|n| format!("{}…", words[..n].join(" "))).find(|cut| role.face().holds(cut, max));
    cut.inspect(|cut| note_shortened(text, cut)).unwrap_or_else(|| text.to_string())
}

/// Back button, note in the top `band`; the title's span.
fn frame(canvas: &mut Canvas, edge: i32, note: &str, has_back: bool, band: i32) -> (i32, i32) {
    let mut x = HEADER_LEFT;
    if has_back {
        button::draw(canvas, &Button::back(BACK));
        x = TITLE_LEFT;
    }
    let mut right = edge;
    if !note.is_empty() {
        right = put_right(canvas, Text::Caption, edge, middle_baseline(Text::Caption, 0, band), note_room(x), note)
            - COLUMN_GAP;
    }
    (x, right)
}
