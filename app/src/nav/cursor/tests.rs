use super::*;

const ROWS: usize = 6;
const TOTAL: usize = 12;

/// Checks that `cursor`'s kept scroll matches what `list` shows.
fn assert_fitted(cursor: RowCursor, total: usize, rows: usize) {
    let mut refit = cursor;
    refit.fit(total, rows);
    assert_eq!(refit, cursor);
    let shown = cursor.list(total, rows, |i| i);
    assert_eq!(shown.first, cursor.first);
    assert_eq!(shown.cursor, (total > 0).then(|| cursor.cursor - cursor.first));
}

#[test]
fn step_keeps_scroll_fitted_across_climbing_wrapping_and_short_lists() {
    let mut cursor = RowCursor::default();
    for _ in 0..=ROWS {
        cursor.step(1, TOTAL, ROWS);
        assert_fitted(cursor, TOTAL, ROWS);
    }
    // Seven rows down: cursor at 7, window starts at 2.
    assert_eq!((cursor.cursor(), cursor.first), (7, 2));
    // Stepping up moves inside the window without shifting it.
    cursor.step(-1, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (6, 2));
    assert_fitted(cursor, TOTAL, ROWS);
    // Wrapping from top to end and back fits each move.
    let mut wrapped = RowCursor::default();
    wrapped.step(-1, TOTAL, ROWS);
    assert_eq!((wrapped.cursor(), wrapped.first), (TOTAL - 1, TOTAL - ROWS));
    assert_fitted(wrapped, TOTAL, ROWS);
    wrapped.step(1, TOTAL, ROWS);
    assert_eq!((wrapped.cursor(), wrapped.first), (0, 0));
    assert_fitted(wrapped, TOTAL, ROWS);
    // Empty and short lists keep first at zero.
    let mut empty = RowCursor { cursor: 5, first: 3 };
    empty.step(1, 0, ROWS);
    assert_eq!((empty.cursor(), empty.first), (0, 0));
    assert_fitted(empty, 0, ROWS);
    let mut short = RowCursor::default();
    for (by, expected) in [(1, 1), (1, 2), (1, 0), (-1, 2), (0, 2)] {
        short.step(by, 3, ROWS);
        assert_eq!((short.cursor(), short.first), (expected, 0));
        assert_fitted(short, 3, ROWS);
    }
    // A list equal to its window wraps without scrolling.
    let mut exact = RowCursor::default();
    exact.step(-1, ROWS, ROWS);
    assert_eq!((exact.cursor(), exact.first), (ROWS - 1, 0));
    assert_fitted(exact, ROWS, ROWS);
    exact.step(1, ROWS, ROWS);
    assert_eq!((exact.cursor(), exact.first), (0, 0));
    assert_fitted(exact, ROWS, ROWS);
    // A zero-row window never underflows.
    let mut zero = RowCursor::default();
    zero.step(2, TOTAL, 0);
    assert_eq!((zero.cursor(), zero.first, zero.list(TOTAL, 0, |i| i).rows.len()), (2, 2, 0));
}

#[test]
fn page_stops_at_ends_and_keeps_scroll_fitted() {
    let mut cursor = RowCursor::default();
    cursor.page(1, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (ROWS, 1));
    assert_fitted(cursor, TOTAL, ROWS);
    cursor.page(2, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (TOTAL - 1, TOTAL - ROWS));
    assert_fitted(cursor, TOTAL, ROWS);
    cursor.page(-1, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (TOTAL - 1 - ROWS, TOTAL - 1 - ROWS));
    assert_fitted(cursor, TOTAL, ROWS);
    cursor.page(-3, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (0, 0));
    assert_fitted(cursor, TOTAL, ROWS);
    // Empty and short lists clamp cleanly.
    let mut short = RowCursor::default();
    short.page(1, 4, ROWS);
    assert_eq!((short.cursor(), short.first), (3, 0));
    assert_fitted(short, 4, ROWS);
    let mut empty = RowCursor { cursor: 4, first: 2 };
    empty.page(1, 0, ROWS);
    assert_eq!((empty.cursor(), empty.first), (0, 0));
    assert_fitted(empty, 0, ROWS);
}

#[test]
fn jump_and_jump_headed_fit_scroll_and_show_headings() {
    let mut cursor = RowCursor::default();
    cursor.jump(9, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (9, 4));
    assert_fitted(cursor, TOTAL, ROWS);
    // Jumping to the window top shows its heading.
    cursor.jump_headed(4, TOTAL, ROWS, true);
    assert_eq!((cursor.cursor(), cursor.first), (4, 3));
    assert_fitted(cursor, TOTAL, ROWS);
    // Jumping above the window shows the heading too.
    cursor.jump_headed(2, TOTAL, ROWS, true);
    assert_eq!((cursor.cursor(), cursor.first), (2, 1));
    assert_fitted(cursor, TOTAL, ROWS);
    // A one-row window still keeps the cursor itself visible.
    let mut narrow = RowCursor { cursor: 5, first: 5 };
    narrow.jump_headed(5, TOTAL, 1, true);
    assert_eq!((narrow.cursor(), narrow.first), (5, 5));
    assert_fitted(narrow, TOTAL, 1);
    // Clamping past the end and on an empty list.
    cursor.jump(99, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (TOTAL - 1, TOTAL - ROWS));
    assert_fitted(cursor, TOTAL, ROWS);
    cursor.jump_headed(0, 0, ROWS, true);
    assert_eq!((cursor.cursor(), cursor.first), (0, 0));
    assert_fitted(cursor, 0, ROWS);
}

#[test]
fn follow_moves_the_window_with_the_cursor_and_clamps_to_the_list() {
    let mut cursor = RowCursor { cursor: 5, first: 2 };
    cursor.follow(8, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (8, 5));
    assert_fitted(cursor, TOTAL, ROWS);
    // Near the bottom, the window stops at the list's end.
    cursor.follow(11, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (11, TOTAL - ROWS));
    assert_fitted(cursor, TOTAL, ROWS);
    // Near the top, the window stops at zero.
    cursor.follow(1, TOTAL, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (1, 0));
    assert_fitted(cursor, TOTAL, ROWS);
    cursor.follow(3, 0, ROWS);
    assert_eq!((cursor.cursor(), cursor.first), (0, 0));
    assert_fitted(cursor, 0, ROWS);
}
