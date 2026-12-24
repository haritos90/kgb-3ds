//! Bars: progress, and the tracks and thumbs that scroll.

use super::measure::THUMB_RADIUS;
use super::parts::{Rect, rect};
use crate::canvas::Canvas;
use crate::model::List;

/// Progress bars by weight: a rule, then thin to thick.
pub(super) const RULE: i32 = 2;
pub(super) const THIN: i32 = 3;
pub(super) const SLIM: i32 = 5;
pub(super) const NORMAL: i32 = 6;
pub(super) const THICK: i32 = 8;
/// The shortest scroll thumb.
const THUMB_MIN: i32 = 12;

/// A track filled `part` of the way in `ink`.
pub(super) fn progress(canvas: &mut Canvas, rect: Rect, part: f32, ink: u32) {
    let colors = canvas.palette;
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, rect.h / 2, colors.track);
    let w = (rect.w as f32 * part.clamp(0.0, 1.0)).round() as i32;
    if w > 0 {
        canvas.round_rect(rect.x, rect.y, w.max(rect.h), rect.h, rect.h / 2, ink);
    }
}

/// A faint touch track, and its thumb when lit.
pub(super) fn track(canvas: &mut Canvas, track: Rect, lit: Option<Rect>) {
    let colors = canvas.palette;
    let radius = track.w.min(track.h) / 2;
    canvas.round_rect(track.x, track.y, track.w, track.h, radius, colors.track);
    if let Some(rect) = lit {
        canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, colors.thumb);
    }
}

/// A card's thin thumb: `shown` of `total`, `along` of `end`.
pub(super) fn card_thumb(canvas: &mut Canvas, track: Rect, (shown, total): (usize, usize), (along, end): (i64, i64)) {
    if let Some(rect) = thumb(track, shown, total, along, end) {
        canvas.round_rect(rect.x, rect.y, rect.w, rect.h, THUMB_RADIUS, canvas.palette.card_thumb);
    }
}

/// The card thumb of a list showing `shown` rows.
pub(super) fn list_thumb<T>(canvas: &mut Canvas, track: Rect, shown: usize, list: &List<T>) {
    let last = list.total.saturating_sub(shown) as i64;
    card_thumb(canvas, track, (shown, list.total), (list.first as i64, last));
}

fn thumb_height(track: Rect, shown: usize, total: usize) -> i32 {
    ((track.h as usize * shown).div_ceil(total) as i32).max(THUMB_MIN)
}

/// The thumb for `shown` of `total`, `along` of `end` down.
pub(super) fn thumb(track: Rect, shown: usize, total: usize, along: i64, end: i64) -> Option<Rect> {
    if shown == 0 || total <= shown || end <= 0 {
        return None;
    }
    let h = thumb_height(track, shown, total);
    let down = i64::from(track.h - h) * along.clamp(0, end) / end;
    Some(rect(track.x, track.y + down as i32, track.w, h))
}

/// The rectangle with its axes swapped.
pub(super) const fn flip(area: Rect) -> Rect {
    rect(area.y, area.x, area.h, area.w)
}

/// How far along `end` puts the thumb's middle at `y`.
pub(super) fn along_at(track: Rect, shown: usize, total: usize, end: i64, y: i32) -> i64 {
    if shown == 0 || total <= shown || end <= 0 {
        return 0;
    }
    let h = thumb_height(track, shown, total);
    let room = i64::from(track.h - h);
    if room <= 0 {
        return 0;
    }
    let down = i64::from(y - track.y - h / 2).clamp(0, room);
    (down * end + room / 2) / room
}
