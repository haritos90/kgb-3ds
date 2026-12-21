//! Sizes the screens share: frames, gaps, radii, rows and bars.

use super::parts::{Rect, rect};
use super::{BOTTOM, TOP};

/// From a screen's edge to its cards.
pub(super) const MARGIN: i32 = 8;

/// The top screen's status bar, hint bar and card between.
pub(super) const STATUS_HEIGHT: i32 = 18;
pub(super) const HINT_BAR: Rect = rect(0, 222, TOP.0, 18);
pub(super) const TOP_CARD: Rect = rect(MARGIN, 24, TOP.0 - 2 * MARGIN, 192);
/// Lines inside the top card, clear of its thumb.
pub(super) const CARD_TEXT_LEFT: i32 = 16;
pub(super) const CARD_TEXT_RIGHT: i32 = 378;
/// The thumb beside the lines of the top card.
pub(super) const CARD_TRACK: Rect = rect(385, 30, 3, 180);

/// The strip over a top-screen list, and its text.
pub(super) const STRIP: Rect = rect(0, 20, TOP.0, 28);
pub(super) const STRIP_TEXT: Rect = rect(MARGIN, 20, TOP.0 - 2 * MARGIN, 28);
/// Where the strip's title starts, after its icon.
pub(super) const STRIP_TITLE_LEFT: i32 = 20;
/// A top-screen list's rows, their right end and thumb.
pub(super) const LIST_TOP: i32 = 51;
pub(super) const LIST_ROW_HEIGHT: i32 = 20;
pub(super) const LIST_RIGHT: i32 = 388;
pub(super) const LIST_TRACK: Rect = rect(394, 53, 3, 162);

/// The touch screen's header; cards start below it.
pub(super) const HEADER_HEIGHT: i32 = 28;
pub(super) const BODY_TOP: i32 = 32;
/// Where a header's title starts and its note ends.
pub(super) const HEADER_LEFT: i32 = 10;
pub(super) const HEADER_RIGHT: i32 = BOTTOM.0 - HEADER_LEFT;
/// Where a header's buttons start.
pub(super) const HEADER_BUTTON_TOP: i32 = 3;
/// A touch-screen card's width between the margins.
pub(super) const CARD_WIDTH: i32 = BOTTOM.0 - 2 * MARGIN;
/// Lines inside a touch-screen card, past its padding.
pub(super) const BODY_TEXT_LEFT: i32 = MARGIN + CARD_PADDING;
pub(super) const BODY_TEXT_RIGHT: i32 = BOTTOM.0 - BODY_TEXT_LEFT;
/// From a touch-screen card's edge to its icon and bars.
pub(super) const CARD_INSET: i32 = 10;
pub(super) const INSET_LEFT: i32 = MARGIN + CARD_INSET;
pub(super) const INSET_RIGHT: i32 = BOTTOM.0 - INSET_LEFT;
/// Filter chips, as near the controls as those to tabs.
pub(super) const CHIPS_TOP: i32 = 142;

/// From a card's edge to its text.
pub(super) const CARD_PADDING: i32 = 12;

/// Between stacked rows, then between close controls.
pub(super) const HAIR_GAP: i32 = 2;
pub(super) const NARROW_GAP: i32 = 3;
/// Between keys, chips and other close neighbours.
pub(super) const TIGHT_GAP: i32 = 4;
/// Between two texts, or text and mark, on a line.
pub(super) const TEXT_GAP: i32 = 6;
/// Between a row's columns, and around a header's parts.
pub(super) const COLUMN_GAP: i32 = 8;
/// Between groups of hints or facts on one line.
pub(super) const GROUP_GAP: i32 = 12;
/// Between buttons in a row.
pub(super) const BUTTON_GAP: i32 = 6;

pub(super) const CARD_RADIUS: i32 = 8;
/// Buttons, and boxes inside a card.
pub(super) const BUTTON_RADIUS: i32 = 6;
pub(super) const ROW_RADIUS: i32 = 5;
/// Tags, icon squares and small buttons.
pub(super) const SMALL_RADIUS: i32 = 4;
pub(super) const THUMB_RADIUS: i32 = 1;
/// A title or file icon's frame on a card.
pub(super) const ICON_FRAME_RADIUS: i32 = 8;
/// One pixel: rims, rules and dashes.
pub(super) const HAIRLINE: i32 = 1;
/// Line width of marks, on their 16 unit grid.
pub(super) const STROKE: f32 = 1.5;

/// A switch's track, and its knob's inset.
pub(super) const SWITCH_WIDTH: i32 = 26;
pub(super) const SWITCH_HEIGHT: i32 = 14;
pub(super) const KNOB_INSET: i32 = 2;
/// A tap this far left still flips a switch.
pub(super) const SWITCH_REACH: i32 = 16;

/// Marks, chevrons and arrows beside text.
pub(super) const MARK_SIDE: i32 = 12;
/// A dot showing a state, such as serving.
pub(super) const DOT_RADIUS: i32 = 3;
/// An icon in a list row or a strip.
pub(super) const ROW_ICON: i32 = 14;
/// A file kind's icon in a card's frame.
pub(super) const KIND_ICON: i32 = 22;
/// A title's icon, as stored.
pub(super) const TITLE_ICON: i32 = 48;
/// The pad drawn where a title has no icon.
pub(super) const TITLE_PLACEHOLDER: i32 = 24;
