//! Rows on the touch screen, and their scroll bar.

use super::bar::{self, along_at, flip, thumb};
use super::measure::{BODY_TOP, HAIR_GAP};
use super::parts::{Rect, rect};
use super::{BOTTOM, MENU_ROWS};
use crate::canvas::Canvas;
use crate::model::{Touch, Window};

const ROW_LEFT: i32 = 6;
const ROW_WIDTH: i32 = BOTTOM.0 - 2 * ROW_LEFT;
/// The scroll bar's track, past the rows' right end.
const BAR_WIDTH: i32 = 12;
const BAR_OUTSET: i32 = 4;
/// Rows end this far left of the bar.
const BAR_GAP: i32 = 4;
/// The track's gap to the screen or card edge.
const BAR_MARGIN: i32 = 2;
/// A press this near the edge takes the bar.
const BAR_REACH: i32 = 36;

/// Where a list's rows sit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Rows {
    pub(super) x: i32,
    pub(super) top: i32,
    pub(super) h: i32,
    pub(super) gap: i32,
    pub(super) shown: usize,
    pub(super) w: i32,
}

pub(super) const MENU_LIST: Rows =
    Rows { x: ROW_LEFT, top: BODY_TOP, h: 26, gap: HAIR_GAP, shown: MENU_ROWS, w: ROW_WIDTH };
/// How the touch-screen menus scroll.
pub const MENU_WINDOW: Window = MENU_LIST.window();

impl Rows {
    /// Listed row `i`, drawn `shift` pixels up.
    pub(super) fn row(self, i: usize, shift: i32) -> Rect {
        rect(self.x, self.top + i as i32 * self.pitch() - shift, self.w, self.h)
    }

    /// Cell `i` of a grid `columns` wide, `gap` apart.
    pub(super) fn cell(self, i: usize, columns: usize, gap: i32) -> Rect {
        let n = columns as i32;
        let w = (self.w - gap * (n - 1)) / n;
        let (column, row) = ((i % columns) as i32, (i / columns) as i32);
        rect(self.x + column * (w + gap), self.top + row * self.pitch(), w, self.h)
    }

    /// From one row's top to the next.
    const fn pitch(self) -> i32 {
        self.h + self.gap
    }

    pub(super) const fn window(self) -> Window {
        Window { rows: self.shown, pitch: self.pitch() }
    }

    /// All the rows together; part rows clip to it.
    pub(super) fn area(self) -> Rect {
        rect(self.x, self.top, self.w, self.shown as i32 * self.pitch() - self.gap)
    }

    /// The rows and a bar beside them.
    pub(super) fn region(self) -> Rect {
        let area = self.area();
        rect(area.x, area.y, area.w + BAR_OUTSET, area.h)
    }

    /// The listed row under a tap; rows own their gap.
    pub(super) fn hit(self, n: usize, shift: i32, x: i32, y: i32) -> Option<Touch> {
        let below = y - self.top;
        let i = self.window().row_at(shift, below);
        let is_inside = (0..BOTTOM.0).contains(&x) && (0..self.shown as i32 * self.pitch()).contains(&below);
        (is_inside && i < n).then_some(Touch::Row(i))
    }

    /// These rows for `total` rows; a scroll bar narrows them.
    pub(super) fn for_total(self, total: usize) -> Rows {
        let w = if self.scrolls(total) { self.w + BAR_OUTSET - BAR_WIDTH - BAR_GAP } else { self.w };
        Rows { w, ..self }
    }

    fn scrolls(self, total: usize) -> bool {
        self.shown > 0 && total > self.shown
    }

    /// A list of `total` at `offset`, if longer than these.
    pub(super) fn scroller(self, offset: i32, total: usize) -> Option<Scroller> {
        let x = self.x - ROW_LEFT;
        let band = rect(x, self.top, BOTTOM.0 - x, self.shown as i32 * self.pitch());
        let list = Scroller { window: self.window(), offset, total, band, bar: Some(self), side: None };
        self.scrolls(total).then_some(list)
    }
}

/// A list longer than its view, dragged by touch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Scroller {
    window: Window,
    /// Pixels scrolled, and every row.
    offset: i32,
    total: usize,
    /// Where a finger drags the list.
    band: Rect,
    /// The rows a touch bar stands beside, on this screen.
    bar: Option<Rows>,
    /// A bar that runs left to right.
    side: Option<Side>,
}

/// A horizontal bar and where a press takes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Side {
    track: Rect,
    reach: Rect,
}

impl Scroller {
    /// A list on the top screen, dragged within `band`.
    pub(super) fn elsewhere(window: Window, offset: i32, total: usize, band: Rect) -> Option<Scroller> {
        (total > window.rows).then_some(Scroller { window, offset, total, band, bar: None, side: None })
    }

    /// A list moved by a bar along `track`.
    pub(super) fn sideways(window: Window, offset: i32, total: usize, track: Rect, reach: Rect) -> Option<Scroller> {
        let side = Some(Side { track, reach });
        (total > window.rows).then_some(Scroller { window, offset, total, band: rect(0, 0, 0, 0), bar: None, side })
    }

    pub(super) fn offset(self) -> i32 {
        self.offset
    }

    /// The farthest the list scrolls.
    pub(super) fn end(self) -> i32 {
        self.window.end(self.total)
    }

    /// Whether `other` is this list, at any offset.
    pub(super) fn is_same_list(self, other: Scroller) -> bool {
        Scroller { offset: other.offset, ..self } == other
    }

    /// The bar's track, as high as its rows.
    fn track(self) -> Option<Rect> {
        if let Some(side) = self.side {
            return Some(side.track);
        }
        let area = self.bar?.area();
        Some(rect(area.right() + BAR_OUTSET - BAR_WIDTH, area.y, BAR_WIDTH, area.h))
    }

    /// Where a press takes the bar.
    pub(super) fn reach(self) -> Option<Rect> {
        if let Some(side) = self.side {
            return Some(side.reach);
        }
        let track = self.track()?;
        let x = track.right() + BAR_MARGIN - BAR_REACH;
        Some(rect(x, track.y, BOTTOM.0 - x, track.h))
    }

    /// Where a finger drags the list.
    pub(super) fn band(self) -> Rect {
        self.band
    }

    /// The offset with the thumb under `x` or `y`.
    pub(super) fn offset_at(self, x: i32, y: i32) -> i32 {
        let Some(track) = self.track() else { return self.offset };
        let end = i64::from(self.end());
        let along = if self.side.is_some() {
            along_at(flip(track), self.window.rows, self.total, end, x)
        } else {
            along_at(track, self.window.rows, self.total, end, y)
        };
        along as i32
    }

    /// The offset once the rows rose `rise` pixels.
    pub(super) fn offset_after(self, rise: i32) -> i32 {
        self.window.clamp(self.offset + rise, self.total)
    }

    /// A faint track and the thumb.
    pub(super) fn draw(self, canvas: &mut Canvas) {
        let Some(track) = self.track() else { return };
        let (along, end) = (i64::from(self.offset), i64::from(self.end()));
        let lit = match self.side {
            Some(_) => thumb(flip(track), self.window.rows, self.total, along, end).map(flip),
            None => thumb(track, self.window.rows, self.total, along, end),
        };
        bar::track(canvas, track, lit);
    }
}

#[cfg(test)]
mod tests;
