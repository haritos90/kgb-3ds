//! Parts of the lists on the top screen.

use super::TOP;
use super::ink::{self, Shape};
use super::measure::{LIST_TOP, ROW_ICON, STRIP, STRIP_TEXT, STRIP_TITLE_LEFT, TIGHT_GAP};
use super::parts::{Rect, rect};
use super::pill::{self, Look, TAG_HEIGHT, TAG_PADDING};
use super::pills::Run;
use super::search;
use super::writing::{middle_baseline, put_mid, put_right};
use crate::canvas::Canvas;
use crate::lang::{Label, Language};
use crate::model::{Focus, List, Tone};
use crate::text::Text;

const PILL_HEIGHT: i32 = TAG_HEIGHT;
const PILL_GAP: i32 = 5;
/// A mark at either end of sliding pills.
const MORE_SIDE: i32 = 10;
const MORE_SLOT: i32 = MORE_SIDE + PILL_GAP;
pub(super) const SUMMARY_WIDTH: i32 = 120;

/// A filter in the strip.
pub(super) struct Pill<'a> {
    pub label: &'a str,
    pub is_on: bool,
}

/// The strip's filters, and how far they slid.
pub(super) struct Pills<'a> {
    pub list: &'a [Pill<'a>],
    pub shift: i32,
}

/// The strip's note, right, in a slot of its own.
pub(super) struct Note<'a> {
    pub text: &'a str,
    pub tone: Tone,
    /// Kept for the note whatever it says.
    pub slot: i32,
    /// A search, in a chip that takes the note's place.
    pub search: &'a str,
}

/// `labels` between `title` and a note `slot` wide.
pub(super) fn pill_run(language: Language, title: Label, labels: &[&str], slot: i32) -> Run {
    let text = STRIP_TEXT;
    let left = text.x + STRIP_TITLE_LEFT + Text::Value.width(language.text(title)) + PILL_GAP;
    let right = text.right() - slot - TIGHT_GAP;
    let widths: Vec<i32> = labels.iter().map(|label| Text::Fine.width(label) + TAG_PADDING).collect();
    let run = Run::new((left, right - left), PILL_GAP, widths.clone());
    // A sliding run keeps room for a mark each end.
    if run.end() == 0 { run } else { Run::new((left + MORE_SLOT, right - left - 2 * MORE_SLOT), PILL_GAP, widths) }
}

/// A filter pill, in the `on` pair when in use.
fn pill(canvas: &mut Canvas, rect: Rect, pill: &Pill, on: (u32, u32)) {
    let colors = canvas.palette;
    let (fill, ink) = if pill.is_on { on } else { (colors.surface, colors.muted_text) };
    pill::draw(canvas, rect, pill.label, Look::round(Text::Fine.inked(ink), fill));
}

/// Icon, title, filters cut at their room's ends, marks, note.
pub(super) fn strip(
    canvas: &mut Canvas,
    shape: &'static [Shape],
    title: Label,
    pills: &Pills,
    note: &Note,
    focus: Focus,
) {
    let colors = canvas.palette;
    let is_target = focus == Focus::List;
    let (on, note_ink) = if is_target {
        ((colors.target, colors.on_target), colors.target)
    } else {
        ((colors.chosen, colors.on_chosen), colors.tone(note.tone))
    };
    canvas.rect(STRIP.x, STRIP.y, STRIP.w, STRIP.h, colors.bar);
    let text = STRIP_TEXT;
    let labels: Vec<&str> = pills.list.iter().map(|pill| pill.label).collect();
    let run = pill_run(canvas.language, title, &labels, note.slot);
    let y = text.y + (text.h - PILL_HEIGHT) / 2;
    let room = run.room(y, PILL_HEIGHT);
    canvas.clipped(room.x, room.y, room.w, room.h, |canvas| {
        run.placed(pills.shift, y, PILL_HEIGHT)
            .into_iter()
            .for_each(|placed| pill(canvas, placed.rect, &pills.list[placed.i], on));
    });
    let mark_y = text.y + (text.h - MORE_SIDE) / 2;
    let (is_before, is_after) = run.sides(pills.shift);
    if is_before {
        ink::icon(canvas, ink::BACK, room.x - MORE_SLOT, mark_y, MORE_SIDE, colors.muted_text);
    }
    if is_after {
        ink::icon(canvas, ink::NEXT, room.right() + PILL_GAP, mark_y, MORE_SIDE, colors.muted_text);
    }
    ink::icon(canvas, shape, text.x, text.y + (text.h - ROW_ICON) / 2, ROW_ICON, colors.accent);
    canvas.text(
        Text::Value,
        text.x + STRIP_TITLE_LEFT,
        middle_baseline(Text::Value, text.y, text.h),
        canvas.label(title),
    );
    if note.search.is_empty() {
        let base = middle_baseline(Text::Detail, text.y, text.h);
        put_right(canvas, Text::Detail.inked(note_ink), text.right(), base, note.slot, note.text);
    } else {
        search::chip(canvas, note.search, focus);
    }
}

/// The `i`th row `height` tall below the strip.
pub(super) fn row_area(i: usize, height: i32) -> Rect {
    rect(0, LIST_TOP + i as i32 * height, TOP.0, height)
}

/// Shown rows whose row or cursor changed; none when scrolled.
pub(super) fn changed_rows<T: PartialEq>(
    before: &List<T>,
    after: &List<T>,
    shown: usize,
    area: impl Fn(usize) -> Rect,
) -> Option<Vec<Rect>> {
    let window = |list: &List<T>| (list.rows.len(), list.first, list.total);
    let is_same =
        |i: &usize| before.rows[*i] == after.rows[*i] && (before.cursor == Some(*i)) == (after.cursor == Some(*i));
    let changed = (0..after.rows.len().min(shown)).filter(|i| !is_same(i));
    (window(before) == window(after)).then(|| changed.map(area).collect())
}

/// The area of `rows` rows below the strip.
pub(super) fn area(row_height: i32, rows: usize) -> Rect {
    rect(0, LIST_TOP, TOP.0, row_height * rows as i32)
}

/// The message of an empty list.
pub(super) fn empty(canvas: &mut Canvas, row_height: i32, rows: usize, message: &str) {
    put_mid(canvas, Text::Empty, area(row_height, rows), message);
}

/// A faint warning wash behind the whole targeted list.
pub(super) fn backdrop(canvas: &mut Canvas, row_height: i32, rows: usize, focus: Focus) {
    if focus == Focus::List {
        let colors = canvas.palette;
        let area = area(row_height, rows);
        canvas.rect(0, area.y, TOP.0, area.h, colors.target_wash);
    }
}
