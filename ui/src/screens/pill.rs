//! Pills, chips and tags: a label on a rounded face.

use super::ink::{self, Shape};
use super::measure::{MARK_SIDE, SMALL_RADIUS};
use super::parts::{Rect, rect};
use super::writing::put_mid;
use crate::canvas::Canvas;
use crate::font::Face;
use crate::palette::Palette;
use crate::text::{Pen, Style, Text};

/// Heights: a tag, a strip's chip, a row's value.
pub(super) const TAG_HEIGHT: i32 = 16;
pub(super) const CHIP_HEIGHT: i32 = 20;
pub(super) const VALUE_HEIGHT: i32 = 20;
/// A chip's text to each of its ends.
pub(super) const CHIP_PADDING: i32 = 8;
/// A tag's text to its ends, both together.
pub(super) const TAG_PADDING: i32 = 12;
/// A chip's text, bolder when chosen.
const CHIP_TEXT: Text = Text::Caption;
const CHOSEN_CHIP_TEXT: Text = Text::Compact;

/// A pill's corners: round ends, or small.
#[derive(Clone, Copy)]
pub(super) enum Corner {
    Round,
    Small,
}

/// A label centred by its advance, or by its ink.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Centre {
    Advance,
    /// Glyphs centred as drawn, for tiny type.
    Ink,
}

/// How a pill looks: corners, text, fill, and any mark.
#[derive(Clone, Copy)]
pub(super) struct Look {
    corner: Corner,
    pen: Pen,
    fill: u32,
    centre: Centre,
    /// A mark at the right end, in the label's ink.
    mark: Option<&'static [Shape]>,
}

impl Look {
    pub(super) fn round(pen: Pen, fill: u32) -> Look {
        Look { corner: Corner::Round, pen, fill, centre: Centre::Advance, mark: None }
    }

    pub(super) fn small(pen: Pen, fill: u32) -> Look {
        Look { corner: Corner::Small, ..Look::round(pen, fill) }
    }

    /// Its label centred by the ink of its glyphs.
    pub(super) fn ink_centred(self) -> Look {
        Look { centre: Centre::Ink, ..self }
    }

    /// With `shape` at its right end.
    pub(super) fn marked(self, shape: &'static [Shape]) -> Look {
        Look { mark: Some(shape), ..self }
    }
}

/// A pill filling `area`, its label in the middle.
pub(super) fn draw(canvas: &mut Canvas, area: Rect, label: &str, look: Look) {
    // Its face keeps its inks, on a lit row too.
    canvas.own_inks(|canvas| face(canvas, area, label, look));
}

fn face(canvas: &mut Canvas, area: Rect, label: &str, look: Look) {
    let radius = match look.corner {
        Corner::Round => area.h / 2,
        Corner::Small => SMALL_RADIUS,
    };
    canvas.round_rect(area.x, area.y, area.w, area.h, radius, look.fill);
    let Some(shape) = look.mark else { return labelled(canvas, area, label, look) };
    labelled(canvas, rect(area.x, area.y, area.w - MARK_SIDE - CHIP_PADDING, area.h), label, look);
    let x = area.right() - CHIP_PADDING - MARK_SIDE;
    ink::icon(canvas, shape, x, area.y + (area.h - MARK_SIDE) / 2, MARK_SIDE, look.pen.ink());
}

fn labelled(canvas: &mut Canvas, rect: Rect, label: &str, look: Look) {
    match look.centre {
        Centre::Advance => put_mid(canvas, look.pen, rect, label),
        Centre::Ink => {
            if let Some((x, base)) = ink_centre(look.pen.face(), rect, label) {
                canvas.text(look.pen, x, base, label);
            }
        }
    }
}

/// Pen and baseline centring the glyphs of `text` in `rect`.
pub(super) fn ink_centre(face: &Face, rect: Rect, text: &str) -> Option<(i32, i32)> {
    let extent = face.extent(text)?;
    // Descenders hang below; what rises above the baseline centres.
    let rise = -extent.top;
    Some((rect.x + (rect.w - extent.width()) / 2 - extent.left, rect.y + (rect.h - rise) / 2 + rise))
}

/// A chip, in the chosen colour when `is_on`.
pub(super) fn chip(colors: &Palette, is_on: bool, fill: u32) -> Look {
    if is_on {
        Look::round(CHOSEN_CHIP_TEXT.inked(colors.on_chosen), colors.chosen)
    } else {
        Look::round(CHIP_TEXT.pen(colors), fill)
    }
}

/// A chip's label width in either face; choosing moves nothing.
pub(super) fn chip_label_w(label: &str) -> i32 {
    CHIP_TEXT.width(label).max(CHOSEN_CHIP_TEXT.width(label))
}

pub(super) fn tag_w(text: &str) -> i32 {
    Text::Detail.width(text) + TAG_PADDING
}

/// A small tag at `x`, `y`; returns its end.
pub(super) fn tag(canvas: &mut Canvas, x: i32, y: i32, text: &str, ink: u32, fill: u32) -> i32 {
    let rect = rect(x, y, tag_w(text), TAG_HEIGHT);
    draw(canvas, rect, text, Look::small(Text::Detail.inked(ink), fill));
    rect.right()
}
