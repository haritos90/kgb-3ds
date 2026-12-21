//! The top card shown with a sign-in code.

use super::card::panel;
use super::clock;
use super::measure::TOP_CARD;
use super::parts::{Rect, rect};
use super::redraw::Part;
use super::writing::{below, put};
use crate::canvas::Canvas;
use crate::lang::Label;
use crate::model::CodeTimer;
use crate::text::Text;

const PADDING: i32 = 14;
const LEFT: i32 = TOP_CARD.x + PADDING;
const ROOM: i32 = TOP_CARD.w - 2 * PADDING;
/// The sentence's first line top, and its most lines.
const SENTENCE_TOP: i32 = 52;
const SENTENCE_LINES: usize = 3;
const VALID_TOP: i32 = 112;
const TIMER_TOP: i32 = 132;
/// The note's first line top, below the timer.
const NOTE_TOP: i32 = 176;
const NOTE_LINES: usize = 2;
/// The line a tick draws again.
const TIMER_LINE: Rect = rect(TOP_CARD.x, TIMER_TOP, TOP_CARD.w, 40);

/// The timer alone changes from one second to the next.
pub(super) const PARTS: [Part<CodeTimer>; 1] =
    [Part { area: TIMER_LINE, is_same: |before, after| before == after, draw: |canvas, left| timer(canvas, *left) }];

fn timer(canvas: &mut Canvas, left: CodeTimer) {
    put(canvas, Text::Display, LEFT, below(Text::Display, TIMER_TOP), ROOM, &clock(left.seconds));
}

/// What the code allows, its time left, and the note.
pub(super) fn draw(canvas: &mut Canvas, left: CodeTimer) {
    panel(canvas, TOP_CARD);
    let pitch = Text::Body.face().line;
    let sentence = canvas.label(Label::QrAccessNote);
    for (i, line) in Text::Body.face().wrap(sentence, ROOM).iter().take(SENTENCE_LINES).enumerate() {
        put(canvas, Text::Body, LEFT, below(Text::Body, SENTENCE_TOP + i as i32 * pitch), ROOM, line);
    }
    let valid = canvas.label(Label::QrValidFor);
    put(canvas, Text::Caption, LEFT, below(Text::Caption, VALID_TOP), ROOM, valid);
    timer(canvas, left);
    let note = canvas.label(Label::QrDurationNote);
    let small = Text::Caption.face().line;
    for (i, line) in Text::Caption.face().wrap(note, ROOM).iter().take(NOTE_LINES).enumerate() {
        put(canvas, Text::Caption, LEFT, below(Text::Caption, NOTE_TOP + i as i32 * small), ROOM, line);
    }
}
