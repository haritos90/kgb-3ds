//! The NAND PIN pad and a protected file's key sequence.

use std::cmp::Ordering;

use super::BOTTOM;
use super::button::{self, ACTION_HEIGHT, Button, Look, Tint};
use super::controls::actions;
use super::keycap;
use super::measure::{
    BUTTON_RADIUS, CARD_WIDTH, GROUP_GAP, HAIRLINE, HEADER_LEFT, MARGIN, SMALL_RADIUS, TEXT_GAP, TIGHT_GAP,
};
use super::page::{Frame, Page, Shape};
use super::parts::{Rect, raised, rect};
use super::rows::Rows;
use super::select::{self, Ring};
use super::writing::{below, middle_baseline, put, put_mid};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::{Command, Key, KeySequence, PAD_COLUMNS, PadKey, PinPad, Touch, Unlock};
use crate::text::Text;

/// The title, then what it is for.
const TITLE_TOP: i32 = 8;
const LINE_TOP: i32 = 30;
const ROOM: i32 = BOTTOM.0 - 2 * HEADER_LEFT;
/// One box per digit, each a dot once typed.
const SLOTS_TOP: i32 = 52;
const SLOT_SIDE: i32 = 22;
const SLOT_DOT: i32 = 4;
/// The pad: four rows of three cells.
const PAD_TOP: i32 = 84;
const CELL_WIDTH: i32 = (CARD_WIDTH - 2 * TIGHT_GAP) / PAD_COLUMNS as i32;
const PAD_WIDTH: i32 = PAD_COLUMNS as i32 * CELL_WIDTH + (PAD_COLUMNS as i32 - 1) * TIGHT_GAP;
const PAD_LEFT: i32 = MARGIN + (CARD_WIDTH - PAD_WIDTH) / 2;
/// The ring round the cell or key in turn.
const RING: i32 = 2 * HAIRLINE;
/// The keys to press, centred under their caption.
const CAPTION_TOP: i32 = 58;
const CAPS_TOP: i32 = 76;
const CAP_SIDE: i32 = 40;
const CAP_GAP: i32 = 8;
const WRONG_TOP: i32 = 126;

impl Page for Unlock {
    /// A key sequence has Cancel; the PIN pad its cells.
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        match self {
            Unlock::Pin(_) => Shape::bare(),
            Unlock::Sequence(_) => Shape::new(None, cancel(language.text(Label::ButtonCancel))),
        }
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        match self {
            Unlock::Pin(pad) => draw_pad(canvas, pad),
            Unlock::Sequence(sequence) => draw_sequence(canvas, sequence),
        }
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    fn touch(&self, _: Language, x: i32, y: i32) -> Option<Touch> {
        match self {
            Unlock::Pin(_) => (0..PadKey::ALL.len()).find(|i| cell(*i).has(x, y)).map(Touch::Row),
            Unlock::Sequence(_) => None,
        }
    }
}

/// The title and the line under it.
fn heading(canvas: &mut Canvas, title: &str, line: &str, tone: u32) {
    let ink = canvas.palette.text;
    put(canvas, Text::Title.inked(ink), HEADER_LEFT, below(Text::Title, TITLE_TOP), ROOM, title);
    put(canvas, Text::Body.inked(tone), HEADER_LEFT, below(Text::Body, LINE_TOP), ROOM, line);
}

/// The pad's rows of cells.
const PAD: Rows = Rows { x: PAD_LEFT, top: PAD_TOP, h: ACTION_HEIGHT, gap: TIGHT_GAP, shown: 4, w: PAD_WIDTH };

/// Cell `i` of the pad, row by row.
fn cell(i: usize) -> Rect {
    PAD.cell(i, PAD_COLUMNS, TIGHT_GAP)
}

/// The ring round the cell or key in turn.
fn ring(is_on: bool) -> Ring {
    Ring { width: RING, is_on }
}

/// A pad key, raised as buttons are; returns its face.
fn key_face(canvas: &mut Canvas, rect: Rect, is_on: bool) -> Rect {
    let (rect, radius) = select::ringed(canvas, rect, BUTTON_RADIUS, ring(is_on));
    raised(canvas, rect, radius, canvas.palette.inset);
    rect
}

fn draw_pad(canvas: &mut Canvas, pad: &PinPad) {
    let colors = canvas.palette;
    heading(canvas, canvas.label(Label::PinPadTitle), &pad.change, colors.muted_text);
    let mut x = HEADER_LEFT;
    for slot in 0..pad.digits {
        let rect = rect(x, SLOTS_TOP, SLOT_SIDE, SLOT_SIDE);
        select::face(canvas, rect, SMALL_RADIUS, ring(slot == pad.typed.len()), colors.inset);
        if slot < pad.typed.len() {
            canvas.circle(rect.x + rect.w / 2, rect.y + rect.h / 2, SLOT_DOT, colors.text);
        }
        x += SLOT_SIDE + TEXT_GAP;
    }
    if pad.is_wrong {
        let base = middle_baseline(Text::Value, SLOTS_TOP, SLOT_SIDE);
        put(canvas, Text::Value.inked(colors.error), x + GROUP_GAP, base, ROOM - x, canvas.label(Label::PinPadWrong));
    }
    for (i, key) in PadKey::ALL.iter().enumerate() {
        let rect = key_face(canvas, cell(i), i == pad.cursor);
        match key.button() {
            Some(binding) => button::draw(
                canvas,
                &Button::new(binding.key, canvas.label(binding.label), Look::Wide(Tint::Plain), rect),
            ),
            None => put_mid(canvas, Text::Title, rect.face(), &digit(*key)),
        }
    }
}

/// A digit cell's face.
fn digit(key: PadKey) -> String {
    match key {
        PadKey::Digit(digit) => digit.to_string(),
        PadKey::Cancel | PadKey::Delete => String::new(),
    }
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
