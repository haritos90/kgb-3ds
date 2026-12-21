//! A list's search: its chip in the strip, its control.

use super::button;
use super::ink;
use super::measure::{COLUMN_GAP, HEADER_BUTTON_TOP, HEADER_HEIGHT, HEADER_RIGHT, MARK_SIDE, STRIP_TEXT, TIGHT_GAP};
use super::parts::{Rect, rect};
use super::pill::TAG_HEIGHT;
use super::writing::{middle_baseline, path_tail};
use crate::canvas::Canvas;
use crate::model::{Focus, Touch};
use crate::text::Text;

/// The most a chip takes of a strip.
const CHIP_MOST: i32 = 120;
const CHIP_PADDING: i32 = 7;
/// The control's face in a page's header.
const CONTROL_WIDTH: i32 = 28;
const CONTROL_HEIGHT: i32 = 22;
const CONTROL: Rect = rect(HEADER_RIGHT - CONTROL_WIDTH, HEADER_BUTTON_TOP, CONTROL_WIDTH, CONTROL_HEIGHT);
/// A tap counts this far around the face.
const REACH: i32 = 6;
/// Where a header's title and note end, before the control.
const HEADER_END: i32 = CONTROL.x - COLUMN_GAP;

/// The strip's room: a chip for `text`, else `normal`.
pub(super) fn room(text: &str, normal: i32) -> i32 {
    if text.is_empty() {
        return normal;
    }
    chip_width(text).max(normal)
}

fn chip_width(text: &str) -> i32 {
    (2 * CHIP_PADDING + MARK_SIDE + TIGHT_GAP + Text::Fine.width(text)).min(CHIP_MOST)
}

/// `text` in a chip, right; its tail if long.
pub(super) fn chip(canvas: &mut Canvas, text: &str, focus: Focus) {
    let colors = canvas.palette;
    let (fill, ink) =
        if focus == Focus::List { (colors.target, colors.on_target) } else { (colors.chosen, colors.on_chosen) };
    let (strip, width) = (STRIP_TEXT, chip_width(text));
    let area = rect(strip.right() - width, strip.y + (strip.h - TAG_HEIGHT) / 2, width, TAG_HEIGHT);
    canvas.round_rect(area.x, area.y, area.w, area.h, area.h / 2, fill);
    let left = area.x + CHIP_PADDING;
    ink::icon(canvas, ink::SEARCH, left, area.y + (area.h - MARK_SIDE) / 2, MARK_SIDE, ink);
    let left = left + MARK_SIDE + TIGHT_GAP;
    let shown = path_tail(Text::Fine, "", text, area.right() - CHIP_PADDING - left);
    let (pen, base) = (Text::Fine.inked(ink), middle_baseline(Text::Fine, area.y, area.h));
    let end = canvas.text(pen, left, base, &shown.folders);
    canvas.text(pen, end, base, &shown.name);
}

/// The header's magnifier; a cross clears a search.
pub(super) fn control(canvas: &mut Canvas, is_searched: bool) {
    button::step(canvas, CONTROL, if is_searched { ink::CROSS } else { ink::SEARCH }, false);
}

/// Where a header's title ends: before the control when `is_on`.
pub(super) fn header_end(is_on: bool) -> i32 {
    if is_on { HEADER_END } else { HEADER_RIGHT }
}

/// A tap on the control.
pub(super) fn touch(x: i32, y: i32) -> Option<Touch> {
    let reach = rect(CONTROL.x - REACH, 0, CONTROL.w + 2 * REACH, HEADER_HEIGHT);
    reach.has(x, y).then_some(Touch::Search)
}
