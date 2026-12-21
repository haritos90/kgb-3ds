//! A sheet: a card raised over the dimmed touch screen.

use super::BOTTOM;
use super::measure::CARD_RADIUS;
use super::parts::{Bevel, Rect, bevelled, rect};
use crate::canvas::Canvas;

/// A sheet's card spans the screen between these.
pub(super) const LEFT: i32 = 16;
pub(super) const WIDTH: i32 = BOTTOM.0 - 2 * LEFT;
/// From a sheet's edge to its text.
pub(super) const PADDING: i32 = 14;
/// The lowest a prompt's card ends, clear of the tabs.
pub(super) const PROMPT_BOTTOM: i32 = 198;
/// The least room above a prompt's card.
pub(super) const PROMPT_TOP_LEAST: i32 = 4;
/// Value and clock sheets centre in the room above this.
const ROOM_BOTTOM: i32 = 206;

/// A sheet's padding, and the gap between its blocks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Spacing {
    pub pad: i32,
    pub gap: i32,
}

/// Choices: roomy, or tight around tick rows and stacks.
pub(super) const CHOICES: Spacing = Spacing { pad: PADDING, gap: 7 };
pub(super) const CHOICES_TIGHT: Spacing = Spacing { pad: 10, gap: 6 };
/// Choices, or facts, under many rows of text.
pub(super) const CHOICES_CRAMPED: Spacing = Spacing { pad: 8, gap: 4 };
/// Clock sheets: plain, or tight around their fields.
pub(super) const CLOCKS: Spacing = Spacing { pad: 12, gap: 6 };
pub(super) const CLOCKS_TIGHT: Spacing = Spacing { pad: 10, gap: 5 };
/// A list of values over the page.
pub(super) const VALUES_PADDING: i32 = 10;

/// Dims the page and raises a sheet's card over it.
pub(super) fn card(canvas: &mut Canvas, rect: Rect) {
    let colors = canvas.palette;
    canvas.shade(0, 0, canvas.w, canvas.h, colors.scrim, colors.scrim_share);
    bevelled(canvas, rect, CARD_RADIUS, colors.sheet, Bevel::sheet(colors));
}

/// A card `height` tall above the tabs, from `least` down.
pub(super) fn centred(height: i32, least: i32) -> Rect {
    rect(LEFT, ((ROOM_BOTTOM - height) / 2).max(least), WIDTH, height)
}
