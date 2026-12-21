//! The button test's motion card: a line per sensor.

use super::card::panel;
use super::diag::{PAD_CARD, PAD_LEFT, PAD_RIGHT, PAD_ROW_PITCH};
use super::measure::{CARD_WIDTH, MARGIN};
use super::parts::rect;
use super::writing::below;
use crate::canvas::Canvas;
use crate::lang::{Label, Marks};
use crate::model::{Axes, Motion};
use crate::text::Text;

/// Stands in for a reading the sensor does not give.
pub(super) const UNKNOWN: &str = "--";

/// The axes' names, over their columns.
const AXES: [&str; 3] = ["X", "Y", "Z"];
/// Decimals shown in g, and in degrees per second.
const ACCEL_PLACES: usize = 2;
const GYRO_PLACES: usize = 0;
/// A column's width: the widest reading with its sign.
const COLUMN_WIDTH: i32 = 54;
/// From the card's top: the heading, then the first line.
const HEAD_TOP: i32 = 10;
const LINES_TOP: i32 = 26;
/// From the last line's top to the card's edge.
const LAST_LINE_TO_EDGE: i32 = 24;
const CARD_HEIGHT: i32 = LINES_TOP + PAD_ROW_PITCH + LAST_LINE_TO_EDGE;

/// `value` signed, with `places` decimals, so columns hold still.
fn signed(marks: Marks, value: f32, places: usize) -> String {
    let step = 10f64.powi(places as i32);
    let rounded = (f64::from(value) * step).round() / step;
    // Under half a step rounds to zero, never minus.
    let text = marks.number(if rounded == 0.0 { 0.0 } else { rounded }, places);
    if text.starts_with('-') { text } else { format!("+{text}") }
}

/// One sensor's three cells, or the unknown mark.
fn cells(marks: Marks, reading: Option<Axes>, places: usize) -> [String; 3] {
    match reading {
        Some(axes) => [axes.x, axes.y, axes.z].map(|value| signed(marks, value, places)),
        None => AXES.map(|_| UNKNOWN.to_string()),
    }
}

/// The right edge of each axis' column.
fn column_rights() -> [i32; 3] {
    [PAD_RIGHT - 2 * COLUMN_WIDTH, PAD_RIGHT - COLUMN_WIDTH, PAD_RIGHT]
}

/// The card under the controls' own.
pub(super) fn card(canvas: &mut Canvas, motion: &Motion) {
    let top = PAD_CARD.bottom() + MARGIN;
    panel(canvas, rect(MARGIN, top, CARD_WIDTH, CARD_HEIGHT));
    let rights = column_rights();
    for (name, right) in AXES.into_iter().zip(rights) {
        canvas.text_right(Text::Caption, right, below(Text::Caption, top + HEAD_TOP), name);
    }
    let lines = [(Label::PadAccel, motion.accel, ACCEL_PLACES), (Label::PadGyro, motion.gyro, GYRO_PLACES)];
    for (i, (label, reading, places)) in lines.into_iter().enumerate() {
        let base = below(Text::Value, top + LINES_TOP + i as i32 * PAD_ROW_PITCH);
        canvas.text(Text::Caption, PAD_LEFT, base, canvas.label(label));
        for (cell, right) in cells(canvas.marks, reading, places).iter().zip(rights) {
            canvas.text_right(Text::Value, right, base, cell);
        }
    }
}
