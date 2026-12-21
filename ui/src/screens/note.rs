//! A brief note over a screen.

use super::measure::HAIRLINE;
use super::parts::{Rect, rect};
use super::writing::put_mid;
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::model::Tone;
use crate::text::Text;

const NOTE_LINE: i32 = 16;
const NOTE_LINES: usize = 2;
const NOTE_PADDING: i32 = 10;
const NOTE_PADDING_V: i32 = 5;
/// Kept clear of the screen's sides.
const NOTE_SIDE: i32 = 4;
const NOTE_RADIUS: i32 = 13;

/// The lines that fit `canvas`, and the pill mid-screen.
fn area(canvas: &Canvas, text: &str) -> (Vec<String>, Rect) {
    let max_w = canvas.w - 2 * NOTE_SIDE;
    let room = max_w - 2 * NOTE_PADDING;
    let mut lines = Text::Body.face().wrap(text, room);
    if lines.len() > NOTE_LINES {
        let rest = lines.split_off(NOTE_LINES - 1).join(" ");
        lines.push(rest);
    }
    let lines: Vec<String> = lines.iter().map(|line| Text::Body.face().fit(line, room, Cut::Middle)).collect();
    let widest = lines.iter().map(|line| Text::Body.width(line)).max().unwrap_or(0);
    let w = (widest + 2 * NOTE_PADDING).min(max_w);
    let h = NOTE_LINE * lines.len().max(1) as i32 + 2 * NOTE_PADDING_V;
    (lines, rect((canvas.w - w) / 2, (canvas.h - h) / 2, w, h))
}

/// Draws a pill of `text` in a screen's middle.
pub fn draw_note(canvas: &mut Canvas, text: &str, tone: Tone) {
    let colors = canvas.palette;
    let ((lines, bounds), rim) = (area(canvas, text), 2 * HAIRLINE);
    canvas.round_rect(
        bounds.x - HAIRLINE,
        bounds.y - HAIRLINE,
        bounds.w + rim,
        bounds.h + rim,
        NOTE_RADIUS + HAIRLINE,
        colors.outline,
    );
    canvas.round_rect(bounds.x, bounds.y, bounds.w, bounds.h, NOTE_RADIUS, colors.sheet);
    for (i, line) in lines.iter().enumerate() {
        let row = rect(
            bounds.x + NOTE_PADDING,
            bounds.y + NOTE_PADDING_V + NOTE_LINE * i as i32,
            bounds.w - 2 * NOTE_PADDING,
            NOTE_LINE,
        );
        put_mid(canvas, Text::Body.inked(colors.tone(tone)), row, line);
    }
}
