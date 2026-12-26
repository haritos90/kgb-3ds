//! The key sequence a NAND change waits for.

use std::cmp::Ordering;

use super::BOTTOM;
use super::button::{Button, Look, Tint};
use super::controls::actions;
use super::keycap;
use super::measure::{BUTTON_RADIUS, HAIRLINE, HEADER_LEFT};
use super::page::{Frame, Page, Shape};
use super::parts::rect;
use super::select::{self, Ring};
use super::writing::{below, put, put_mid};
use crate::canvas::Canvas;
use crate::lang::{Label, Locale};
use crate::model::{Command, Key, KeySequence};
use crate::text::Text;

/// The title, then what it is for.
const TITLE_TOP: i32 = 8;
const LINE_TOP: i32 = 30;
pub(super) const ROOM: i32 = BOTTOM.0 - 2 * HEADER_LEFT;
/// The ring round the key in turn.
const RING: i32 = 2 * HAIRLINE;
/// The keys to press, centred under their caption.
const CAPTION_TOP: i32 = 58;
const CAPS_TOP: i32 = 76;
const CAP_SIDE: i32 = 40;
const CAP_GAP: i32 = 8;
const WRONG_TOP: i32 = 126;

impl Page for KeySequence {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        Shape::new(None, cancel(language.text(Label::ButtonCancel)))
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        draw_sequence(canvas, self);
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }
}

/// The title and the line under it.
fn heading(canvas: &mut Canvas, title: &str, line: &str, tone: u32) {
    let ink = canvas.palette.text;
    put(canvas, Text::Title.inked(ink), HEADER_LEFT, below(Text::Title, TITLE_TOP), ROOM, title);
    put(canvas, Text::Body.inked(tone), HEADER_LEFT, below(Text::Body, LINE_TOP), ROOM, line);
}

/// The ring round the key in turn.
fn ring(is_on: bool) -> Ring {
    Ring { width: RING, is_on }
}

/// The touch Cancel button, as B.
fn cancel(label: &str) -> Vec<Button<'static>> {
    let quiet = |button: Button<'static>| Button { look: Look::Wide(Tint::Quiet), ..button };
    actions(&[Command::new(Key::B, label)]).into_iter().map(quiet).collect()
}

fn draw_sequence(canvas: &mut Canvas, sequence: &KeySequence) {
    let colors = canvas.palette;
    heading(canvas, &sequence.change, &sequence.reason, colors.tone(sequence.tone));
    let middle = BOTTOM.0 / 2;
    canvas.text_center(Text::Caption, middle, below(Text::Caption, CAPTION_TOP), canvas.label(Label::SequenceCaption));
    let count = sequence.keys.len() as i32;
    let width = count * CAP_SIDE + (count - 1).max(0) * CAP_GAP;
    let mut x = middle - width / 2;
    for (i, key) in sequence.keys.iter().enumerate() {
        let rect = rect(x, CAPS_TOP, CAP_SIDE, CAP_SIDE);
        let (fill, ink) = match i.cmp(&sequence.done) {
            Ordering::Less => (colors.chosen, colors.on_chosen),
            Ordering::Equal => (colors.inset, colors.text),
            Ordering::Greater => (colors.inset, colors.muted_text),
        };
        select::face(canvas, rect, BUTTON_RADIUS, ring(i == sequence.done), fill);
        put_mid(canvas, Text::Display.inked(ink), rect, keycap::label(*key));
        x += CAP_SIDE + CAP_GAP;
    }
    if sequence.is_wrong {
        canvas.text_center(
            Text::Value.inked(colors.error),
            middle,
            below(Text::Value, WRONG_TOP),
            canvas.label(Label::SequenceWrong),
        );
    }
}
