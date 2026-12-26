//! The reader: one column down both screens, in three sizes.

mod notes;
mod source;

use super::bar;
use super::card::panel;
use super::heading;
use super::measure::{CARD_PADDING, CARD_RADIUS, MARGIN, STATUS_HEIGHT};
use super::page::{Frame, Page, Shape};
use super::parts::{Rect, rect};
use super::rows::Scroller;
use super::writing::{clip, middle_baseline, put, time_room};
use super::{BOTTOM, TOP};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Locale;
use crate::model::{List, ReaderRow, ReaderSize, ReaderView, Window};
use crate::text::Text;

pub use notes::{NoteText, Paragraph, paragraphs};
pub use source::{Anchor, Outcome, ReaderInput, ReaderText, Source, TextSource, reader_input, reader_rows, resize};

/// The column is as wide as the touch screen's cards.
const COLUMN_WIDTH: i32 = BOTTOM.0 - 2 * MARGIN;
pub(super) const TEXT_WIDTH: i32 = COLUMN_WIDTH - 2 * CARD_PADDING;
/// The card above the first row; none at the hinge.
const TOP_PADDING: i32 = 8;
/// How far a row's first glyph starts before its pen.
const LEFT_REACH: i32 = 1;
/// The highest top row start, under the status row.
const TOP_FIRST: i32 = STATUS_HEIGHT + TOP_PADDING + 1;
const TEXT_LEFT_TOP: i32 = (TOP.0 - COLUMN_WIDTH) / 2 + CARD_PADDING;
const TEXT_LEFT_BOTTOM: i32 = MARGIN + CARD_PADDING;
const BOTTOM_COLUMN: Rect = rect(MARGIN, 0, COLUMN_WIDTH, BOTTOM.1);
/// The thumb, in the top card's right padding.
const THUMB_WIDTH: i32 = 3;
const THUMB_INSET: i32 = 4;
/// A finger drags the column anywhere on the touch screen.
const BAND: Rect = rect(0, 0, BOTTOM.0, BOTTOM.1);
/// From a note's dot to its text.
const NOTE_INDENT: i32 = 10;
const DOT_RADIUS: i32 = 2;
const DOT_LEFT: i32 = 3;
/// Each size's row pitch: a quarter to a third more.
const SMALLEST_PITCH: i32 = 14;
const SMALLER_PITCH: i32 = 14;
const SMALL_PITCH: i32 = 15;
const MEDIUM_PITCH: i32 = 16;
const LARGE_PITCH: i32 = 20;
const LARGER_PITCH: i32 = 24;
const LARGEST_PITCH: i32 = 28;

/// How one size lays the column out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReaderLayout {
    /// The face reading text takes.
    pub text: Text,
    pub pitch: i32,
    /// Whole rows on the top and the touch screen.
    pub top_rows: usize,
    pub bottom_rows: usize,
}

/// The layout of `size`: face, pitch, rows per screen.
pub const fn reader_layout(size: ReaderSize) -> ReaderLayout {
    let (text, pitch) = match size {
        ReaderSize::Smallest => (Text::Read10, SMALLEST_PITCH),
        ReaderSize::Smaller => (Text::Detail, SMALLER_PITCH),
        ReaderSize::Small => (Text::Read12, SMALL_PITCH),
        ReaderSize::Medium => (Text::Body, MEDIUM_PITCH),
        ReaderSize::Large => (Text::Read15, LARGE_PITCH),
        ReaderSize::Larger => (Text::Read18, LARGER_PITCH),
        ReaderSize::Largest => (Text::Read21, LARGEST_PITCH),
    };
    ReaderLayout {
        text,
        pitch,
        top_rows: ((TOP.1 - TOP_FIRST) / pitch) as usize,
        bottom_rows: (BOTTOM.1 / pitch) as usize,
    }
}

/// Both screens' rows at `size`, scrolled together.
pub const fn reader_window(size: ReaderSize) -> Window {
    let layout = reader_layout(size);
    Window { rows: layout.top_rows + layout.bottom_rows, pitch: layout.pitch }
}

impl ReaderLayout {
    /// The top screen's rows; they end at the hinge.
    const fn top_area(self) -> Rect {
        let h = self.top_rows as i32 * self.pitch;
        rect(TEXT_LEFT_TOP, TOP.1 - h, TEXT_WIDTH, h)
    }

    /// The touch screen's rows, from the hinge down.
    const fn bottom_area(self) -> Rect {
        rect(TEXT_LEFT_BOTTOM, 0, TEXT_WIDTH, self.bottom_rows as i32 * self.pitch)
    }

    /// Column pixels above the touch screen's first row.
    const fn bottom_start(self) -> i32 {
        self.top_rows as i32 * self.pitch
    }

    const fn top_column(self) -> Rect {
        let top = self.top_area().y - TOP_PADDING;
        rect(TEXT_LEFT_TOP - CARD_PADDING, top, COLUMN_WIDTH, TOP.1 - top)
    }

    const fn track(self) -> Rect {
        let area = self.top_area();
        rect(self.top_column().right() - THUMB_INSET - THUMB_WIDTH, area.y, THUMB_WIDTH, area.h)
    }
}

const _: () = assert!(reader_layout(ReaderSize::Small).top_column().y > STATUS_HEIGHT);
const _: () = assert!(reader_layout(ReaderSize::Large).top_area().right() < reader_layout(ReaderSize::Large).track().x);

/// The top screen's part of `total` rows that `row` makes.
pub fn reader_top(total: usize, offset: i32, size: ReaderSize, row: impl FnMut(usize) -> ReaderRow) -> ReaderView {
    view(total, offset, (size, false), row)
}

/// The touch screen's part: the rows after the top's.
pub fn reader_bottom(total: usize, offset: i32, size: ReaderSize, row: impl FnMut(usize) -> ReaderRow) -> ReaderView {
    view(total, offset, (size, true), row)
}

/// The rows one screen touches, the column `offset` pixels down.
fn view(
    total: usize,
    offset: i32,
    (size, below): (ReaderSize, bool),
    row: impl FnMut(usize) -> ReaderRow,
) -> ReaderView {
    let layout = reader_layout(size);
    let offset = reader_window(size).clamp(offset, total);
    let (start, shown) = if below { (layout.bottom_start(), layout.bottom_rows) } else { (0, layout.top_rows) };
    let touched = Window { rows: shown, pitch: layout.pitch }.touched(offset + start, total);
    let first = touched.start;
    let rows = List { rows: touched.map(row).collect(), cursor: None, first, total };
    ReaderView { rows, offset, base: 0, size }
}

fn row(canvas: &mut Canvas, (area, layout): (Rect, ReaderLayout), top: i32, line: &ReaderRow) {
    let (colors, pitch, text) = (canvas.palette, layout.pitch, layout.text);
    let middle = area.x + area.w / 2;
    match line {
        ReaderRow::Gap => {}
        ReaderRow::Title(title) => {
            let shown = clip(Text::Title, title, area.w, Cut::End);
            canvas.text_center(Text::Title, middle, middle_baseline(Text::Title, top, pitch), &shown);
        }
        ReaderRow::Change(change) => {
            let shown = clip(Text::Value, change, area.w, Cut::End);
            canvas.text_center(
                Text::Value.inked(colors.muted_text),
                middle,
                middle_baseline(Text::Value, top, pitch),
                &shown,
            );
        }
        ReaderRow::Aside(aside) => {
            let shown = clip(Text::Caption, aside, area.w, Cut::End);
            canvas.text_center(Text::Caption, middle, middle_baseline(Text::Caption, top, pitch), &shown);
        }
        ReaderRow::Version(version) => {
            heading::ruled(canvas, rect(area.x, top, area.w, pitch), Text::Value.inked(colors.accent), version);
        }
        ReaderRow::First(line) => {
            canvas.circle(area.x + DOT_LEFT + DOT_RADIUS, top + pitch / 2, DOT_RADIUS, colors.accent);
            put(canvas, text, area.x + NOTE_INDENT, middle_baseline(text, top, pitch), area.w - NOTE_INDENT, line);
        }
        ReaderRow::More(line) => {
            put(canvas, text, area.x + NOTE_INDENT, middle_baseline(text, top, pitch), area.w - NOTE_INDENT, line);
        }
        ReaderRow::Line(line) => {
            put(canvas, text, area.x, middle_baseline(text, top, pitch), area.w, line);
        }
        ReaderRow::Logged { time, text: line, tone } => {
            // The time keeps its small face on the text's baseline.
            let (base, room) = (middle_baseline(text, top, pitch), time_room());
            canvas.text(Text::Caption, area.x, base, time);
            put(canvas, text.inked(colors.tone(*tone)), area.x + room, base, area.w - room, line);
        }
    }
}

/// Where the ink of rows in `area` lands.
const fn inked(area: Rect) -> Rect {
    rect(area.x - LEFT_REACH, area.y, area.w + LEFT_REACH, area.h)
}

/// The view's rows in `area`, which starts `start` pixels down.
fn rows_in(canvas: &mut Canvas, area: Rect, view: &ReaderView, start: i32) {
    let (layout, bounds) = (reader_layout(view.size), inked(area));
    canvas.clipped(bounds.x, bounds.y, bounds.w, bounds.h, |canvas| {
        for (i, line) in view.rows.rows.iter().enumerate() {
            let top = area.y + (view.rows.first + i) as i32 * layout.pitch - view.offset - start;
            row(canvas, (area, layout), top, line);
        }
    });
}

pub(super) fn top(canvas: &mut Canvas, view: &ReaderView) {
    let layout = reader_layout(view.size);
    let area = layout.top_column();
    // Its corners fall past the edge; it runs on below.
    panel(canvas, rect(area.x, area.y, area.w, area.h + CARD_RADIUS));
    rows_in(canvas, layout.top_area(), view, 0);
    column_thumb(canvas, view);
}

fn column_thumb(canvas: &mut Canvas, view: &ReaderView) {
    let (window, total) = (reader_window(view.size), view.rows.total);
    let track = reader_layout(view.size).track();
    bar::card_thumb(canvas, track, (window.rows, total), (i64::from(view.offset), i64::from(window.end(total))));
}

/// A view's first row and offset since the column opened.
fn placed(view: &ReaderView) -> (usize, i32) {
    (view.rows.first + view.base, view.offset + view.base as i32 * reader_layout(view.size).pitch)
}

/// Whether rows both views touch agree, by place.
fn is_same_column(before: &ReaderView, after: &ReaderView) -> bool {
    let ((before_rows, a_first), (after_rows, b_first)) =
        ((&before.rows.rows, placed(before).0), (&after.rows.rows, placed(after).0));
    let (from, to) = (a_first.max(b_first), (a_first + before_rows.len()).min(b_first + after_rows.len()));
    before.size == after.size && from < to && (from..to).all(|i| before_rows[i - a_first] == after_rows[i - b_first])
}

/// Whether the view's rows fill its area, `shown` rows high.
fn is_full(view: &ReaderView, shown: usize) -> bool {
    view.rows.rows.len() == shown + usize::from(view.offset % reader_layout(view.size).pitch != 0)
}

/// Moves drawn rows by the scroll; draws the entering strip.
fn shift(canvas: &mut Canvas, below: bool, before: &ReaderView, after: &ReaderView) -> bool {
    let layout = reader_layout(after.size);
    let (area, start, shown) = if below {
        (layout.bottom_area(), layout.bottom_start(), layout.bottom_rows)
    } else {
        (layout.top_area(), 0, layout.top_rows)
    };
    let by = placed(after).1 - placed(before).1;
    // Unmoved with the same rows: only the thumb changes.
    if by == 0 {
        return placed(before).0 == placed(after).0 && before.size == after.size && before.rows.rows == after.rows.rows;
    }
    let is_whole = is_full(before, shown) && is_full(after, shown);
    if by.abs() >= area.h || !is_whole || !is_same_column(before, after) {
        return false;
    }
    let bounds = inked(area);
    canvas.shift_up(bounds.x, bounds.y, bounds.w, bounds.h, by);
    let top = if by > 0 { bounds.bottom() - by } else { bounds.y };
    let strip = rect(bounds.x, top, bounds.w, by.abs());
    let ink = canvas.palette.panel;
    canvas.clipped(strip.x, strip.y, strip.w, strip.h, |canvas| {
        canvas.rect(strip.x, strip.y, strip.w, strip.h, ink);
        rows_in(canvas, area, after, start);
    });
    true
}

/// The top screen scrolled: rows moved, the thumb drawn again.
pub(super) fn redraw_top(canvas: &mut Canvas, before: &ReaderView, after: &ReaderView) -> bool {
    if !shift(canvas, false, before, after) {
        return false;
    }
    let (track, ink) = (reader_layout(after.size).track(), canvas.palette.panel);
    canvas.rect(track.x, track.y, track.w, track.h, ink);
    column_thumb(canvas, after);
    true
}

/// The touch screen scrolled: rows moved, the strip drawn.
pub(super) fn redraw_bottom(canvas: &mut Canvas, before: &ReaderView, after: &ReaderView) -> bool {
    shift(canvas, true, before, after)
}

/// The column's lower part; B alone leaves it.
impl Page for ReaderView {
    fn shape(&self, _: Locale) -> Shape<'_> {
        Shape::bare()
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        let (area, layout) = (BOTTOM_COLUMN, reader_layout(self.size));
        // Past both edges: the card has no ends here.
        panel(canvas, rect(area.x, area.y - CARD_RADIUS, area.w, area.h + 2 * CARD_RADIUS));
        rows_in(canvas, layout.bottom_area(), self, layout.bottom_start());
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    /// The column, dragged anywhere on the touch screen.
    fn scroller(&self) -> Option<Scroller> {
        Scroller::elsewhere(reader_window(self.size), self.offset, self.rows.total, BAND)
    }
}

#[cfg(test)]
mod tests;
