//! The one line being typed, on the strip.

use std::ops::Range;

use super::super::ink;
use super::super::measure::{BUTTON_RADIUS, HAIRLINE, MARK_SIDE, TEXT_GAP};
use super::super::parts::{Rect, rect};
use super::super::writing::{clip, middle_baseline};
use super::{BACK, KEY_INSET, STRIP_KEY, TOP_ROW, skin};
use crate::canvas::Canvas;
use crate::edit::clusters;
use crate::font::Cut;
use crate::model::{KeyAction, Keyboard, LineField, Spot};
use crate::text::Text;

const TEXT: Text = Text::Value;
const PADDING: i32 = 8;
const CARET_WIDTH: i32 = 2;
/// From the field's top and bottom to the caret.
const CARET_INSET: i32 = 8;

/// The field from Cancel to `end`, where Done starts.
fn area(end: i32) -> Rect {
    let x = BACK.right() + 2 * KEY_INSET;
    rect(x, TOP_ROW.y, end - 2 * KEY_INSET - x, TOP_ROW.h)
}

/// The cross that empties the line, at the field's end.
fn cross(area: Rect) -> Rect {
    rect(area.right() - STRIP_KEY, area.y, STRIP_KEY, area.h)
}

/// Where the cross answers; an empty line shows none.
pub(super) fn cross_face(board: &Keyboard, end: i32) -> Option<Rect> {
    board.strip_line().filter(|line| !line.text.is_empty()).map(|_| cross(area(end)))
}

/// The part of `line` around its caret that fits `room`.
fn window(line: &LineField, room: i32) -> Range<usize> {
    let (text, end) = (line.text.as_str(), line.text.len());
    if TEXT.width(text) <= room {
        return 0..end;
    }
    let caret = line.caret.min(end);
    // Half the room follows the caret, near the end less.
    let after = TEXT.width(&text[caret..]).min(room / 2);
    let before = |start: &usize| TEXT.width(&text[*start..caret]) <= room - after;
    let steps = std::iter::successors(Some(caret), |at| (*at > 0).then(|| clusters::previous(text, *at)));
    let start = steps.take_while(before).last().unwrap_or(caret);
    let fits = |stop: &usize| TEXT.width(&text[start..*stop]) <= room;
    let steps = std::iter::successors(Some(caret), |at| (*at < end).then(|| clusters::next(text, *at)));
    start..steps.take_while(fits).last().unwrap_or(caret)
}

/// The line in its frame, its caret, then the cross.
pub(super) fn draw(canvas: &mut Canvas, board: &Keyboard, end: i32) {
    let Some(line) = board.strip_line() else { return };
    let (colors, area) = (canvas.palette, area(end));
    canvas.round_rect(area.x, area.y, area.w, area.h, BUTTON_RADIUS, colors.accent);
    let inner = rect(area.x + HAIRLINE, area.y + HAIRLINE, area.w - 2 * HAIRLINE, area.h - 2 * HAIRLINE);
    canvas.round_rect(inner.x, inner.y, inner.w, inner.h, BUTTON_RADIUS - HAIRLINE, colors.surface);
    let left = area.x + PADDING;
    let base = middle_baseline(TEXT, area.y, area.h);
    let mut caret = left;
    if line.text.is_empty() {
        let hint = clip(TEXT, line.hint, area.right() - PADDING - left, Cut::End);
        canvas.text(TEXT.inked(colors.muted_text), left + CARET_WIDTH + HAIRLINE, base, &hint);
    } else {
        let cross = cross(area);
        let shown = window(line, cross.x - TEXT_GAP - left);
        canvas.text(TEXT, left, base, &line.text[shown.clone()]);
        caret += TEXT.width(&line.text[shown.start..line.caret.clamp(shown.start, shown.end)]);
        draw_cross(canvas, board, cross);
    }
    canvas.rect(caret, area.y + CARET_INSET, CARET_WIDTH, area.h - 2 * CARET_INSET, colors.accent);
}

fn draw_cross(canvas: &mut Canvas, board: &Keyboard, area: Rect) {
    let is_pressed = board.pressed == Some(Spot::Clear);
    let (fill, ink) = skin(canvas, board, (Spot::Clear, Some(KeyAction::Clear)), area);
    let ink = if is_pressed { ink } else { canvas.palette.muted_text };
    if is_pressed {
        canvas.round_rect(area.x, area.y, area.w, area.h, BUTTON_RADIUS, fill);
    }
    let (x, y) = (area.x + (area.w - MARK_SIDE) / 2, area.y + (area.h - MARK_SIDE) / 2);
    ink::icon(canvas, ink::CROSS, x, y, MARK_SIDE, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: i32 = 120;
    const NAME: &str = "Moonlit Keep - Symphony of the Dusk (USA).bin";

    fn shown(text: &str, caret: usize) -> (&str, bool) {
        let line = LineField { caret, ..LineField::new(text, "", 0) };
        let part = window(&line, ROOM);
        assert!(TEXT.width(&text[part.clone()]) <= ROOM, "{caret}: {part:?}");
        (&text[part.clone()], part.start <= caret && caret <= part.end)
    }

    #[test]
    fn a_line_that_fits_shows_whole() {
        assert_eq!(shown("quarry", 2), ("quarry", true));
        assert_eq!(shown("", 0), ("", true));
    }

    #[test]
    fn a_longer_line_always_shows_its_caret() {
        for (at, _) in NAME.char_indices() {
            assert!(shown(NAME, at).1, "{at}");
        }
        assert!(NAME.starts_with(shown(NAME, 0).0), "its start with the caret there");
        assert!(NAME.ends_with(shown(NAME, NAME.len()).0), "its end with the caret there");
        let (middle, _) = shown(NAME, 22);
        assert!(!NAME.starts_with(middle) && !NAME.ends_with(middle), "{middle}");
    }

    #[test]
    fn a_longer_line_is_cut_between_whole_letters() {
        let long = "e\u{301}t\u{e9} \u{65b0}\u{5cf6} \u{1F600} ".repeat(12);
        let next = |at: &usize| (*at < long.len()).then(|| clusters::next(&long, *at));
        let edges: Vec<usize> = std::iter::successors(Some(0), next).collect();
        for (&caret, room) in edges.iter().flat_map(|caret| (ROOM / 2..ROOM).map(move |room| (caret, room))) {
            let part = window(&LineField { caret, ..LineField::new(&long, "", 0) }, room);
            let place = format!("{caret} in {room}: {part:?}");
            assert!(part.start <= caret && caret <= part.end, "{place}");
            assert!(edges.contains(&part.start) && edges.contains(&part.end), "{place}");
            let width = TEXT.width(&long[part]);
            assert!(room / 2 < width && width <= room, "{place}: {width}");
        }
    }
}
