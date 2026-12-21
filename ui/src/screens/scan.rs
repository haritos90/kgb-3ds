//! The scan screen: the live picture, and what to do.

use std::slice;

use super::button::{Button, Look, Tint};
use super::controls::actions;
use super::measure::HEADER_LEFT;
use super::page::{Frame, Page, Shape};
use super::prompt::balanced;
use super::writing::{below, put};
use super::{BOTTOM, TOP};
use crate::canvas::Canvas;
use crate::lang::Locale;
use crate::model::{Corner, ScanCard, Viewfinder};
use crate::text::Text;

/// The title, then two rows each for aim and hint.
const TITLE_TOP: i32 = 8;
const AIM_TOP: i32 = 44;
const HINT_TOP: i32 = 96;
const PITCH: i32 = 18;
const ROOM: i32 = BOTTOM.0 - 2 * HEADER_LEFT;
/// The outline's width, in pixels.
const STROKE: i32 = 3;

/// The picture whole, with a read code outlined.
pub(super) fn top(canvas: &mut Canvas, viewfinder: &Viewfinder) {
    match &viewfinder.picture {
        Some(rows) => canvas.blit(0, 0, TOP.0, rows),
        None => canvas.clear(canvas.palette.surface),
    }
    let Some(corners) = &viewfinder.outline else { return };
    let ink = canvas.palette.accent;
    for (i, from) in corners.iter().enumerate() {
        stroke(canvas, *from, corners[(i + 1) % corners.len()], ink);
    }
}

/// A line from `from` to `to`, square by square.
fn stroke(canvas: &mut Canvas, from: Corner, to: Corner, ink: u32) {
    let steps = (to.x - from.x).abs().max((to.y - from.y).abs()).max(1);
    for step in 0..=steps {
        let x = from.x + (to.x - from.x) * step / steps;
        let y = from.y + (to.y - from.y) * step / steps;
        canvas.rect(x - STROKE / 2, y - STROKE / 2, STROKE, STROKE, ink);
    }
}

/// `text` in up to two balanced rows from `top`.
fn rows(canvas: &mut Canvas, text: &str, top: i32, ink: u32) {
    for (i, row) in balanced(Text::Body, text, ROOM).iter().enumerate() {
        put(canvas, Text::Body.inked(ink), HEADER_LEFT, below(Text::Body, top + i as i32 * PITCH), ROOM, row);
    }
}

impl Page for ScanCard {
    /// Cancel alone, as B.
    fn shape(&self, _: Locale) -> Shape<'_> {
        let quiet = |button: Button<'static>| Button { look: Look::Wide(Tint::Quiet), ..button };
        Shape::new(None, actions(slice::from_ref(&self.cancel)).into_iter().map(quiet).collect())
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        let colors = canvas.palette;
        put(canvas, Text::Title.inked(colors.text), HEADER_LEFT, below(Text::Title, TITLE_TOP), ROOM, &self.title);
        rows(canvas, &self.aim, AIM_TOP, colors.text);
        rows(canvas, &self.hint.text, HINT_TOP, colors.tone(self.hint.tone));
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }
}
