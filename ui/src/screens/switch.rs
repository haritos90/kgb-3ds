//! An on and off switch: rounded track, round knob.

use super::measure::{KNOB_INSET, SWITCH_HEIGHT, SWITCH_REACH, SWITCH_WIDTH};
use super::parts::{Rect, rect};
use super::writing::put;
use crate::canvas::Canvas;
use crate::lang::Label;
use crate::text::Text;

/// The track ending at `right`, in the middle of `row`.
pub(super) fn track(row: Rect, right: i32) -> Rect {
    rect(right - SWITCH_WIDTH, row.y + (row.h - SWITCH_HEIGHT) / 2, SWITCH_WIDTH, SWITCH_HEIGHT)
}

/// Where a tap flips it, to the row's end.
pub(super) fn reach(track: Rect, row: Rect) -> Rect {
    let x = track.x - SWITCH_REACH;
    rect(x, row.y, row.right() - x, row.h)
}

/// On: chosen track, knob right. Off: muted track, knob left.
pub(super) fn draw(canvas: &mut Canvas, track: Rect, is_on: bool, fade: impl Fn(u32) -> u32) {
    let colors = canvas.palette;
    let fill = if is_on { colors.chosen } else { colors.switch_off };
    canvas.round_rect(track.x, track.y, track.w, track.h, track.h / 2, fade(fill));
    let side = track.h - 2 * KNOB_INSET;
    let x = if is_on { track.right() - KNOB_INSET - side } else { track.x + KNOB_INSET };
    canvas.round_rect(x, track.y + KNOB_INSET, side, side, side / 2, fade(colors.knob));
}

/// The name, then `note` or the default; ends by `right`.
pub(super) fn label(
    canvas: &mut Canvas,
    (x, base, right): (i32, i32, i32),
    (name, note): (&str, Option<&str>),
    default: Option<bool>,
    (ink, quiet): (u32, u32),
) {
    let end = put(canvas, Text::Body.inked(ink), x, base, right - x, name);
    let words = |canvas: &Canvas, is_on: bool| {
        let word = canvas.label(if is_on { Label::ValueOn } else { Label::ValueOff });
        canvas.language.fill(Label::SwitchDefault, &[word])
    };
    if let Some(note) = note.map(str::to_string).or_else(|| default.map(|is_on| words(canvas, is_on))) {
        let at = end + Text::Body.width(" ");
        put(canvas, Text::Body.inked(quiet), at, base, right - at, &note);
    }
}
