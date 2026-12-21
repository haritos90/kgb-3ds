//! Touch-screen lists scrolled in pixels, and their glide.

use std::ops::Range;

use super::List;

/// Fractions of a pixel a glide counts in.
const SUBPIXELS: i32 = 256;
/// The speed a glide keeps each frame, of 256.
const GLIDE_KEEP: i32 = 221;
/// Slower than this, in subpixels per frame, a glide stops.
const GLIDE_STOP: i32 = SUBPIXELS / 2;
/// Flicks slower than a pixel a frame do not glide.
const GLIDE_START: i32 = SUBPIXELS;
/// The fastest glide, in pixels per frame.
const GLIDE_TOP: i32 = 48;
/// Finger heights kept to measure a flick.
const TRAIL_FRAMES: usize = 5;

/// Steps `by` rows from `cursor` among `total`, wrapping.
pub fn wrap(cursor: usize, by: i32, total: usize) -> usize {
    if total == 0 {
        return cursor;
    }
    (cursor.min(total - 1) as i64 + i64::from(by)).rem_euclid(total as i64) as usize
}

/// A list's view: rows shown whole, and their pitch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Window {
    pub rows: usize,
    /// From one row's top to the next.
    pub pitch: i32,
}

impl Window {
    /// The farthest a list of `total` rows scrolls.
    pub fn end(self, total: usize) -> i32 {
        total.saturating_sub(self.rows) as i32 * self.pitch
    }

    pub fn clamp(self, offset: i32, total: usize) -> i32 {
        offset.clamp(0, self.end(total))
    }

    /// The first row the view touches.
    pub fn first(self, offset: i32) -> usize {
        (offset.max(0) / self.pitch) as usize
    }

    /// Pixels of the first row above the view.
    pub fn shift(self, offset: i32) -> i32 {
        offset.max(0) % self.pitch
    }

    /// The row `y` pixels below the view's top.
    pub fn row_at(self, offset: i32, y: i32) -> usize {
        ((offset + y).max(0) / self.pitch) as usize
    }

    /// The rows the view touches, part rows included.
    pub fn touched(self, offset: i32, total: usize) -> Range<usize> {
        let first = self.first(offset);
        let end = first + self.rows + usize::from(self.shift(offset) > 0);
        first.min(total)..end.min(total)
    }

    /// The rows the view shows whole.
    pub fn whole(self, offset: i32, total: usize) -> Range<usize> {
        let start = self.first(offset) + usize::from(self.shift(offset) > 0);
        start.min(total)..(self.first(offset) + self.rows).min(total)
    }

    /// The offset nearest `offset` that shows row `i` whole.
    pub fn reveal(self, offset: i32, i: usize, total: usize) -> i32 {
        let top = i as i32 * self.pitch;
        let lowest = top - (self.rows as i32 - 1) * self.pitch;
        self.clamp(offset.clamp(lowest, top), total)
    }

    /// The offset showing row `i` near the middle.
    pub fn centre(self, i: usize, total: usize) -> i32 {
        let above = self.rows.saturating_sub(1) / 2;
        self.clamp(i.saturating_sub(above) as i32 * self.pitch, total)
    }
}

/// Whether `row` is among `rows`, in a const context.
const fn is_among(rows: &[usize], row: usize) -> bool {
    let mut at = 0;
    while at < rows.len() && rows[at] != row {
        at += 1;
    }
    at < rows.len()
}

/// A cursor, and its list's scroll in pixels.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Place {
    cursor: usize,
    offset: i32,
    /// Heading rows: the cursor steps past them.
    headings: &'static [usize],
}

impl Place {
    /// On row `cursor`, scrolled to show it near the middle.
    pub fn at(cursor: usize, total: usize, window: Window) -> Place {
        let cursor = cursor.min(total.saturating_sub(1));
        Place { cursor, offset: window.centre(cursor, total), headings: &[] }
    }

    /// Top of a list with `headings`, on its first row.
    pub const fn headed(headings: &'static [usize]) -> Place {
        let mut cursor = 0;
        while is_among(headings, cursor) {
            cursor += 1;
        }
        Place { cursor, offset: 0, headings }
    }

    pub fn cursor(self) -> usize {
        self.cursor
    }

    pub fn offset(self) -> i32 {
        self.offset
    }

    fn is_heading(&self, row: usize) -> bool {
        is_among(self.headings, row)
    }

    /// Whether `row` may hold the cursor while rows `shown` show.
    fn rests(&self, row: usize, shown: &Range<usize>) -> bool {
        let is_headed = row > 0 && self.is_heading(row - 1);
        !self.is_heading(row) && (!is_headed || shown.contains(&(row - 1)))
    }

    /// Steps `by` rows, wrapping past headings, in view.
    pub fn step(&mut self, by: i32, total: usize, window: Window) {
        self.cursor = wrap(self.cursor, by, total);
        for _ in 0..total {
            if by == 0 || !self.is_heading(self.cursor) {
                break;
            }
            self.cursor = wrap(self.cursor, by.signum(), total);
        }
        self.fit(total, window);
    }

    /// Moves the cursor `by` rows within the list, in view.
    pub fn nudge(&mut self, by: i32, total: usize, window: Window) {
        self.cursor = self.cursor.saturating_add_signed(by as isize).min(total.saturating_sub(1));
        self.fit(total, window);
    }

    /// Moves the cursor to `cursor`, in view.
    pub fn jump(&mut self, cursor: usize, total: usize, window: Window) {
        self.cursor = cursor;
        self.fit(total, window);
    }

    /// Scrolls to `offset`; the cursor stays shown, under its heading.
    pub fn scroll(&mut self, offset: Option<i32>, total: usize, window: Window) {
        let Some(offset) = offset else { return };
        self.offset = window.clamp(offset, total);
        let whole = window.whole(self.offset, total);
        if whole.is_empty() {
            self.cursor = self.cursor.min(total.saturating_sub(1));
            return;
        }
        let clamped = self.cursor.clamp(whole.start, whole.end - 1);
        let below = (clamped..whole.end).find(|row| self.rests(*row, &whole));
        let above = (whole.start..=clamped).rev().find(|row| self.rests(*row, &whole));
        // The nearest such row, inward from where it left.
        let found = if self.cursor >= whole.end { above.or(below) } else { below.or(above) };
        self.cursor = found.unwrap_or(clamped);
    }

    /// Selects listed row `i`; true when it was selected already.
    pub fn tap(&mut self, i: usize, total: usize, window: Window) -> bool {
        self.fit(total, window);
        if total == 0 {
            return false;
        }
        let at = (window.first(self.offset) + i).min(total - 1);
        if self.is_heading(at) {
            return false;
        }
        let same = at == self.cursor;
        self.cursor = at;
        self.offset = window.reveal(self.offset, at, total);
        // An edge row also scrolls, so touch reaches every row.
        let whole = window.whole(self.offset, total);
        if at + 1 == whole.end && whole.end < total {
            self.offset = window.reveal(self.offset, at + 1, total);
        } else if at == whole.start && at > 0 {
            self.offset = window.reveal(self.offset, at - 1, total);
        }
        self.fit(total, window);
        same
    }

    /// Keeps the cursor off headings, shown under its heading.
    pub fn fit(&mut self, total: usize, window: Window) {
        let cursor = self.cursor.min(total.saturating_sub(1));
        let below = (cursor..total).find(|row| !self.is_heading(*row));
        self.cursor = below.or_else(|| (0..cursor).rev().find(|row| !self.is_heading(*row))).unwrap_or(cursor);
        self.offset = window.reveal(self.offset, self.cursor, total);
        if self.cursor > 0 && self.is_heading(self.cursor - 1) {
            self.offset = window.reveal(self.offset, self.cursor - 1, total);
        }
    }

    /// Builds the rows the view touches.
    pub fn list<T>(&self, total: usize, window: Window, row: impl FnMut(usize) -> T) -> List<T> {
        let shown = self.fitted(total, window);
        let rows = window.touched(shown.offset, total);
        List {
            cursor: (total > 0).then(|| shown.cursor - rows.start),
            first: rows.start,
            rows: rows.map(row).collect(),
            total,
        }
    }

    /// Pixels of the first listed row above the view.
    pub fn shift(&self, total: usize, window: Window) -> i32 {
        window.shift(self.fitted(total, window).offset)
    }

    fn fitted(&self, total: usize, window: Window) -> Place {
        let mut shown = *self;
        shown.fit(total, window);
        shown
    }
}

/// The finger's latest heights while it drags, oldest first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Trail {
    heights: [i32; TRAIL_FRAMES],
    length: usize,
}

impl Trail {
    pub(crate) fn new(y: i32) -> Trail {
        Trail { heights: [y; TRAIL_FRAMES], length: 1 }
    }

    /// The trail with `y` as its newest height.
    pub(crate) fn with(mut self, y: i32) -> Trail {
        self.heights.rotate_left(1);
        self.heights[TRAIL_FRAMES - 1] = y;
        self.length = (self.length + 1).min(TRAIL_FRAMES);
        self
    }

    /// How fast the finger rises, in subpixels per frame.
    pub(crate) fn speed(self) -> i32 {
        let oldest = self.heights[TRAIL_FRAMES - self.length];
        let frames = self.length as i32 - 1;
        if frames == 0 { 0 } else { (oldest - self.heights[TRAIL_FRAMES - 1]) * SUBPIXELS / frames }
    }
}

/// A list moving on after a flick, slower each frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Glide {
    /// The offset, in subpixels.
    at: i32,
    /// Subpixels per frame.
    speed: i32,
}

impl Glide {
    /// From `offset` at `speed` subpixels a frame; none when slow.
    pub(crate) fn new(offset: i32, speed: i32) -> Option<Glide> {
        let top = GLIDE_TOP * SUBPIXELS;
        (speed.abs() >= GLIDE_START).then_some(Glide { at: offset * SUBPIXELS, speed: speed.clamp(-top, top) })
    }

    /// The next frame's offset up to `end`; none once stopped.
    pub(crate) fn step(&mut self, end: i32) -> Option<i32> {
        if self.speed.abs() < GLIDE_STOP {
            return None;
        }
        let limit = end.max(0) * SUBPIXELS;
        self.at = (self.at + self.speed).clamp(0, limit);
        let is_at_end = self.at == 0 || self.at == limit;
        self.speed = if is_at_end { 0 } else { self.speed * GLIDE_KEEP / SUBPIXELS };
        Some((self.at + SUBPIXELS / 2) / SUBPIXELS)
    }
}

#[cfg(test)]
mod tests;
