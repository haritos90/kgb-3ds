//! The speed tile: all jobs together, now and lately.

use super::card::panel;
use super::measure::{COLUMN_GAP, HAIRLINE, STROKE};
use super::parts::{Rect, rect};
use super::size;
use super::writing::{middle_baseline, put, put_right};
use crate::canvas::Canvas;
use crate::lang::Label;
use crate::model::AllSpeed;
use crate::text::Text;

/// The head, the speed now, then the graph below.
const HEAD: (i32, i32) = (6, 12);
const NOW: (i32, i32) = (18, 16);
const GRAPH_TOP: i32 = 36;
const GRAPH_HEIGHT: i32 = 26;
/// Points the graph spreads over its width.
const POINTS: usize = 60;
/// Room above the peak.
const HEADROOM: f32 = 2.0;
/// How strongly the ground under the line tints, of 255.
const FILL: u32 = 46;

pub(super) fn draw(canvas: &mut Canvas, tile: Rect, speed: &AllSpeed) {
    let (colors, locale) = (canvas.palette, canvas.locale());
    panel(canvas, tile);
    let (left, right) = (tile.x + COLUMN_GAP, tile.right() - COLUMN_GAP);
    let muted = Text::Read10.inked(colors.muted_text);
    let base = middle_baseline(muted, tile.y + HEAD.0, HEAD.1);
    let end = put(canvas, muted, left, base, right - left, canvas.label(Label::SpeedWindow)) + COLUMN_GAP;
    let peak = locale.language.fill(Label::PeakRate, &[&size(speed.peak, locale)]);
    put_right(canvas, muted, right, base, right - end, &peak);
    let now = locale.language.fill(Label::RatePerSecond, &[&size(speed.now, locale)]);
    put(canvas, Text::Value, left, middle_baseline(Text::Value, tile.y + NOW.0, NOW.1), right - left, &now);
    graph(canvas, rect(left, tile.y + GRAPH_TOP, right - left, GRAPH_HEIGHT), speed, colors.install_job);
}

/// The last minute as a line over a tinted ground.
fn graph(canvas: &mut Canvas, area: Rect, speed: &AllSpeed, ink: u32) {
    let recent = &speed.history[speed.history.len().saturating_sub(POINTS)..];
    let top = recent.iter().copied().max().unwrap_or(0).max(1) as f32;
    let step = (area.w - 1) as f32 / (POINTS - 1) as f32;
    // Newest at the right; a rest runs along the foot.
    let height = |back: f32| {
        let at = (recent.len() as f32 - 1.0 - back).max(0.0);
        let sample = |i: usize| recent.get(i).copied().unwrap_or(0) as f32;
        let (before, after) = (sample(at as usize), sample(at as usize + 1));
        if back > recent.len() as f32 - 1.0 { 0.0 } else { (before + (after - before) * at.fract()) / top }
    };
    let foot = (area.h - HAIRLINE) as f32 - STROKE / 2.0;
    let y = |x: i32| foot - height((area.w - 1 - x) as f32 / step) * (foot - HEADROOM);
    let mut mask = canvas.spare_mask(area.w, area.h);
    for x in 1..area.w {
        mask.line(((x - 1) as f32, y(x - 1)), (x as f32, y(x)), STROKE);
    }
    for x in 0..area.w {
        let line = y(x).ceil() as i32;
        canvas.shade(area.x + x, area.y + line, 1, area.h - line, ink, FILL);
    }
    mask.paint(canvas, area.x, area.y, ink);
    canvas.give_back(mask);
}
