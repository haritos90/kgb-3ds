use super::*;

/// Six rows of 28 pixels, as the touch-screen menus.
const MENU: Window = Window { rows: 6, pitch: 28 };
/// Thirteen settings.
const TOTAL: usize = 13;

#[test]
fn an_offset_names_its_first_row_and_the_part_hidden() {
    assert_eq!(MENU.end(TOTAL), 7 * 28);
    assert_eq!((MENU.end(6), MENU.end(3), MENU.end(0)), (0, 0, 0));
    for (offset, first, shift) in [(0, 0, 0), (1, 0, 1), (27, 0, 27), (28, 1, 0), (95, 3, 11), (196, 7, 0)] {
        assert_eq!((MENU.first(offset), MENU.shift(offset)), (first, shift), "{offset}");
    }
    assert_eq!([-5, 0, 100, 196, 400].map(|offset| MENU.clamp(offset, TOTAL)), [0, 0, 100, 196, 196]);
}

#[test]
fn part_rows_are_touched_but_not_whole() {
    assert_eq!((MENU.touched(0, TOTAL), MENU.whole(0, TOTAL)), (0..6, 0..6));
    assert_eq!((MENU.touched(10, TOTAL), MENU.whole(10, TOTAL)), (0..7, 1..6));
    assert_eq!((MENU.touched(28, TOTAL), MENU.whole(28, TOTAL)), (1..7, 1..7));
    assert_eq!((MENU.touched(196, TOTAL), MENU.whole(196, TOTAL)), (7..13, 7..13));
    // A short list: every row whole.
    assert_eq!((MENU.touched(0, 4), MENU.whole(0, 4)), (0..4, 0..4));
}

#[test]
fn hits_count_from_the_offset() {
    // The top, a gap, a part row's last pixel.
    assert_eq!([0, 26, 27, 28, 167].map(|y| MENU.row_at(0, y)), [0, 0, 0, 1, 5]);
    assert_eq!([0, 17, 18, 167].map(|y| MENU.row_at(10, y)), [0, 0, 1, 6]);
}

#[test]
fn reveal_moves_the_least_to_show_a_row_whole() {
    assert_eq!(MENU.reveal(0, 3, TOTAL), 0);
    assert_eq!(MENU.reveal(0, 6, TOTAL), 28);
    assert_eq!(MENU.reveal(10, 6, TOTAL), 28);
    assert_eq!(MENU.reveal(10, 0, TOTAL), 0);
    assert_eq!(MENU.reveal(150, 12, TOTAL), 196);
    assert_eq!(MENU.reveal(150, 2, TOTAL), 56);
    // Near the middle, on a row, within the ends.
    assert_eq!([0, 2, 5, 12].map(|i| MENU.centre(i, TOTAL)), [0, 0, 84, 196]);
}

#[test]
fn a_drag_keeps_the_cursor_on_whole_rows() {
    let mut place = Place { cursor: 0, offset: 0, ..Place::default() };
    place.scroll(Some(40), TOTAL, MENU);
    assert_eq!((place.offset(), place.cursor), (40, 2));
    place.scroll(Some(500), TOTAL, MENU);
    assert_eq!((place.offset(), place.cursor), (196, 7));
    place.cursor = 12;
    place.scroll(Some(-9), TOTAL, MENU);
    assert_eq!((place.offset(), place.cursor), (0, 5));
    place.scroll(None, TOTAL, MENU);
    assert_eq!((place.offset(), place.cursor), (0, 5));
}

#[test]
fn a_tap_on_a_part_row_selects_it_and_shows_it() {
    let mut place = Place { cursor: 3, offset: 10, ..Place::default() };
    // Listed row 0 is the part row above.
    assert!(!place.tap(0, TOTAL, MENU));
    assert_eq!((place.cursor, place.offset()), (0, 0));
    let mut place = Place { cursor: 3, offset: 10, ..Place::default() };
    // The foot's part row; the edge rule shows one more.
    assert!(!place.tap(6, TOTAL, MENU));
    assert_eq!((place.cursor, place.offset()), (6, 56));
    let mut place = Place { cursor: 3, offset: 28, ..Place::default() };
    assert!(place.tap(2, TOTAL, MENU));
    assert_eq!((place.cursor, place.offset()), (3, 28));
    assert!(!Place::default().tap(0, 0, MENU));
}

#[test]
fn the_pad_scrolls_just_enough_to_show_the_cursor() {
    let mut place = Place { cursor: 5, offset: 10, ..Place::default() };
    place.step(1, TOTAL, MENU);
    assert_eq!((place.cursor(), place.offset()), (6, 28));
    place.step(-7, TOTAL, MENU);
    assert_eq!((place.cursor(), place.offset()), (12, 196));
    place.nudge(3, TOTAL, MENU);
    assert_eq!((place.cursor(), place.offset()), (12, 196));
    place.nudge(-12, TOTAL, MENU);
    assert_eq!((place.cursor(), place.offset()), (0, 0));
    assert_eq!([wrap(0, -1, 5), wrap(4, 1, 5), wrap(9, 1, 5), wrap(3, 2, 0)], [4, 0, 0, 3]);
}

#[test]
fn a_list_holds_the_touched_rows_and_the_shift() {
    let place = Place { cursor: 4, offset: 40, ..Place::default() };
    let list = place.list(TOTAL, MENU, |i| i);
    assert_eq!((list.rows, list.cursor, list.first, list.total), ((1..8).collect(), Some(3), 1, TOTAL));
    assert_eq!(place.shift(TOTAL, MENU), 12);
    // A cursor off the view brings the view to it.
    let stale = Place { cursor: 12, offset: 0, ..Place::default() };
    assert_eq!((stale.list(TOTAL, MENU, |i| i).first, stale.shift(TOTAL, MENU)), (7, 0));
    let empty = Place::default().list(0, MENU, |i| i);
    assert_eq!((empty.rows.len(), empty.cursor), (0, None));
    assert_eq!(Place::at(9, TOTAL, MENU), Place { cursor: 9, offset: 196, ..Place::default() });
}

#[test]
fn a_flick_takes_the_speed_of_its_last_frames() {
    assert_eq!(Trail::new(100).speed(), 0);
    let rising = [96, 90, 82, 72].iter().fold(Trail::new(100), |trail, y| trail.with(*y));
    assert_eq!(rising.speed(), 7 * SUBPIXELS);
    // Only the newest five heights count.
    let late = rising.with(72).with(72).with(72).with(72);
    assert_eq!(late.speed(), 0);
    assert_eq!(Trail::new(50).with(60).speed(), -10 * SUBPIXELS);
}

#[test]
fn a_glide_slows_to_a_stop_within_half_a_second() {
    assert_eq!(Glide::new(0, SUBPIXELS - 1), None);
    let mut fastest = Glide::new(0, 1000 * SUBPIXELS).unwrap();
    let offsets: Vec<i32> = std::iter::from_fn(|| fastest.step(10_000)).collect();
    assert!(offsets.len() <= 32, "{} frames", offsets.len());
    assert_eq!(offsets[0], GLIDE_TOP);
    assert!(offsets.windows(2).all(|pair| pair[1] >= pair[0]));
    let mut slow = Glide::new(100, -2 * SUBPIXELS).unwrap();
    let back: Vec<i32> = std::iter::from_fn(|| slow.step(196)).collect();
    assert!(back.len() <= 10 && *back.last().unwrap() > 85, "{back:?}");
}

#[test]
fn a_glide_stops_at_either_end() {
    let mut up = Glide::new(180, 20 * SUBPIXELS).unwrap();
    assert_eq!(std::iter::from_fn(|| up.step(196)).collect::<Vec<_>>(), [196]);
    let mut down = Glide::new(30, -20 * SUBPIXELS).unwrap();
    assert_eq!(std::iter::from_fn(|| down.step(196)).collect::<Vec<_>>(), [10, 0]);
}

/// Headings over groups of two, one, four and two rows.
const HEADINGS: [usize; 4] = [0, 3, 5, 10];

#[test]
fn a_headed_list_opens_on_its_first_row_under_its_heading() {
    let place = Place::headed(&HEADINGS);
    assert_eq!((place.cursor, place.offset()), (1, 0));
    assert_eq!(Place::headed(&[]).cursor, 0);
}

#[test]
fn up_and_down_step_past_headings_and_wrap() {
    let stepped = |cursor: usize, by: i32| {
        let mut place = Place { cursor, ..Place::headed(&HEADINGS) };
        place.step(by, TOTAL, MENU);
        place.cursor()
    };
    assert_eq!([stepped(2, 1), stepped(4, -1), stepped(4, 1), stepped(6, -1)], [4, 2, 6, 4]);
    // Past the first heading to the last row, and back.
    assert_eq!((stepped(1, -1), stepped(12, 1)), (12, 1));
}

#[test]
fn the_first_row_of_a_group_shows_its_heading() {
    let mut place = Place { cursor: 4, offset: 4 * 28, ..Place::headed(&HEADINGS) };
    place.fit(TOTAL, MENU);
    assert_eq!((place.cursor, place.offset()), (4, 3 * 28));
    // Put on a heading, the cursor moves below it.
    let mut on_heading = Place { cursor: 10, offset: 0, ..Place::headed(&HEADINGS) };
    on_heading.fit(TOTAL, MENU);
    assert_eq!((on_heading.cursor, on_heading.offset()), (11, 6 * 28));
}

#[test]
fn a_scroll_lands_on_a_row_whose_heading_shows() {
    let scrolled = |cursor: usize, offset: i32| {
        let mut place = Place { cursor, ..Place::headed(&HEADINGS) };
        place.scroll(Some(offset), TOTAL, MENU);
        (place.cursor, place.offset())
    };
    // Rows 3 to 8: the heading on top holds nothing.
    assert_eq!(scrolled(1, 3 * 28), (4, 3 * 28));
    // Rows 4 to 9: without row 4's heading, the next.
    assert_eq!(scrolled(1, 4 * 28), (6, 4 * 28));
    // Up from the end: the lowest row allowed.
    assert_eq!(scrolled(12, 0), (4, 0));
    // A cursor that rests in view stays.
    assert_eq!(scrolled(7, 4 * 28), (7, 4 * 28));
}

#[test]
fn a_tap_on_a_heading_does_nothing() {
    let mut place = Place { cursor: 7, offset: 4 * 28, ..Place::headed(&HEADINGS) };
    let before = place;
    // Visible row 1 is row 5, a heading.
    assert!(!place.tap(1, TOTAL, MENU));
    assert_eq!(place, before);
    assert!(!place.tap(2, TOTAL, MENU));
    assert_eq!((place.cursor, place.offset()), (6, 4 * 28));
}

/// Checks that `place`'s kept scroll matches what `list` shows.
fn assert_fitted(place: Place, total: usize, window: Window) {
    assert_eq!(place.fitted(total, window), place);
    let shown = place.list(total, window, |i| i);
    assert_eq!(shown.first, window.first(place.offset()));
    assert_eq!(place.shift(total, window), window.shift(place.offset()));
}

#[test]
fn step_keeps_scroll_fitted_across_climbing_wrapping_and_short_lists() {
    let mut place = Place::default();
    for _ in 0..=MENU.rows {
        place.step(1, TOTAL, MENU);
        assert_fitted(place, TOTAL, MENU);
    }
    // Seven down: row 7 at bottom, offset two rows.
    assert_eq!((place.cursor(), place.offset()), (7, 2 * 28));
    // Stepping up moves inside the window without shifting it.
    place.step(-1, TOTAL, MENU);
    assert_eq!((place.cursor(), place.offset()), (6, 2 * 28));
    assert_fitted(place, TOTAL, MENU);
    // Wrapping from top to end and back fits each move.
    let mut wrapped = Place::default();
    wrapped.step(-1, TOTAL, MENU);
    assert_eq!((wrapped.cursor(), wrapped.offset()), (TOTAL - 1, MENU.end(TOTAL)));
    assert_fitted(wrapped, TOTAL, MENU);
    wrapped.step(1, TOTAL, MENU);
    assert_eq!((wrapped.cursor(), wrapped.offset()), (0, 0));
    assert_fitted(wrapped, TOTAL, MENU);
    // Empty and short lists keep offset at zero.
    let mut empty = Place { cursor: 5, offset: 56, ..Place::default() };
    empty.step(1, 0, MENU);
    assert_eq!((empty.cursor(), empty.offset()), (0, 0));
    assert_fitted(empty, 0, MENU);
    let mut short = Place::default();
    for expected in [1, 2, 0, 2] {
        let by = if expected == 2 && short.cursor() == 0 { -1 } else { 1 };
        short.step(by, 3, MENU);
        assert_eq!((short.cursor(), short.offset()), (expected, 0));
        assert_fitted(short, 3, MENU);
    }
    // A list equal to its window wraps without scrolling.
    let mut exact = Place::default();
    exact.step(-1, MENU.rows, MENU);
    assert_eq!((exact.cursor(), exact.offset()), (MENU.rows - 1, 0));
    assert_fitted(exact, MENU.rows, MENU);
    exact.step(1, MENU.rows, MENU);
    assert_eq!((exact.cursor(), exact.offset()), (0, 0));
    assert_fitted(exact, MENU.rows, MENU);
}

#[test]
fn step_on_headed_and_dragged_lists_fits_in_the_same_call() {
    let mut headed = Place::headed(&HEADINGS);
    headed.step(-1, TOTAL, MENU);
    assert_eq!((headed.cursor(), headed.offset()), (TOTAL - 1, MENU.end(TOTAL)));
    assert_fitted(headed, TOTAL, MENU);
    headed.step(1, TOTAL, MENU);
    assert_eq!((headed.cursor(), headed.offset()), (1, 0));
    assert_fitted(headed, TOTAL, MENU);
    // Stepping up past heading 5 reveals heading 3.
    let mut mid = Place { cursor: 6, offset: 4 * 28, ..Place::headed(&HEADINGS) };
    mid.step(-1, TOTAL, MENU);
    assert_eq!((mid.cursor(), mid.offset()), (4, 3 * 28));
    assert_fitted(mid, TOTAL, MENU);
    // Moves inside a dragged window keep its offset.
    let mut dragged = Place::default();
    dragged.scroll(Some(40), TOTAL, MENU);
    assert_eq!((dragged.cursor(), dragged.offset()), (2, 40));
    dragged.step(0, TOTAL, MENU);
    assert_eq!((dragged.cursor(), dragged.offset()), (2, 40));
    dragged.step(1, TOTAL, MENU);
    assert_eq!((dragged.cursor(), dragged.offset()), (3, 40));
    assert_fitted(dragged, TOTAL, MENU);
}

#[test]
fn jump_and_at_clamp_and_fit_the_scroll() {
    let mut place = Place::headed(&HEADINGS);
    place.jump(10, TOTAL, MENU);
    assert_eq!((place.cursor(), place.offset()), (11, 6 * 28));
    assert_fitted(place, TOTAL, MENU);
    place.jump(99, TOTAL, MENU);
    assert_eq!((place.cursor(), place.offset()), (TOTAL - 1, MENU.end(TOTAL)));
    assert_fitted(place, TOTAL, MENU);
    place.jump(4, 0, MENU);
    assert_eq!((place.cursor(), place.offset()), (0, 0));
    assert_fitted(place, 0, MENU);
    assert_eq!((Place::at(99, TOTAL, MENU).cursor(), Place::at(99, 0, MENU).cursor()), (TOTAL - 1, 0));
    assert_fitted(Place::at(99, TOTAL, MENU), TOTAL, MENU);
    // Nudge, tap and scroll keep the scroll fitted too.
    let mut moved = Place::default();
    moved.nudge(10, TOTAL, MENU);
    assert_fitted(moved, TOTAL, MENU);
    moved.tap(0, TOTAL, MENU);
    assert_fitted(moved, TOTAL, MENU);
    moved.scroll(Some(40), TOTAL, MENU);
    assert_fitted(moved, TOTAL, MENU);
    let mut narrow = Place::headed(&HEADINGS);
    narrow.tap(1, TOTAL, Window { rows: 2, pitch: 28 });
    assert_fitted(narrow, TOTAL, Window { rows: 2, pitch: 28 });
}
