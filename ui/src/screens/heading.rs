//! Heading rows: a section's name over the rows below.

use super::measure::{COLUMN_GAP, HAIRLINE, TEXT_GAP};
use super::parts::Rect;
use super::writing::{middle_baseline, put, put_right};
use crate::canvas::Canvas;
use crate::text::{Style, Text};

/// The name at left, a note at right within `note_room`.
pub(super) fn noted(canvas: &mut Canvas, (row, note_room): (Rect, i32), name: &str, note: &str) {
    let left =
        put_right(canvas, Text::Caption, row.right(), middle_baseline(Text::Caption, row.y, row.h), note_room, note);
    put(canvas, Text::Heading, row.x, middle_baseline(Text::Heading, row.y, row.h), left - COLUMN_GAP - row.x, name);
}

/// The name in `pen`, then a rule to the end.
pub(super) fn ruled(canvas: &mut Canvas, row: Rect, pen: impl Style, name: &str) {
    let end = put(canvas, pen, row.x, middle_baseline(pen, row.y, row.h), row.w, name);
    let left = end + TEXT_GAP;
    canvas.rect(left, row.y + row.h / 2, row.right() - left, HAIRLINE, canvas.palette.divider);
}
