use super::*;

const SHORT: Rows = Rows { shown: 4, ..MENU_LIST };

#[test]
fn the_thumb_lands_under_the_finger() {
    for (rows, total) in [(MENU_LIST, 7), (MENU_LIST, 13), (SHORT, 12), (MENU_LIST, 120)] {
        let scroller = rows.scroller(0, total).unwrap();
        let track = scroller.track().unwrap();
        assert_eq!(
            (scroller.offset_at(0, track.y), scroller.offset_at(0, track.y + track.h - 1)),
            (0, scroller.end()),
            "{total}"
        );
        // Beyond the track the list stops at either end.
        assert_eq!((scroller.offset_at(0, 0), scroller.offset_at(0, 240)), (0, scroller.end()), "{total}");
        let thumb_h = thumb(track, rows.shown, total, 0, 1).unwrap().h;
        for y in track.y + thumb_h / 2..track.y + track.h - thumb_h / 2 {
            let offset = scroller.offset_at(0, y);
            let rect = thumb(track, rows.shown, total, i64::from(offset), i64::from(scroller.end())).unwrap();
            assert!((rect.y + rect.h / 2 - y).abs() <= 1, "{total} rows: finger {y}, thumb {}", rect.y + rect.h / 2);
        }
    }
}

#[test]
fn rows_follow_the_finger_and_stop_at_the_ends() {
    let scroller = MENU_LIST.scroller(40, 13).unwrap();
    let rises = [0, 1, 27, -40, -41, 156, 157, 400];
    assert_eq!(rises.map(|rise| scroller.offset_after(rise)), [40, 41, 67, 0, 0, 196, 196, 196]);
    assert_eq!(scroller.end(), 7 * 28);
}

#[test]
fn a_list_that_fits_has_no_bar_and_keeps_its_width() {
    for total in [0, 1, 5, 6] {
        assert_eq!(MENU_LIST.scroller(0, total), None, "{total}");
        assert_eq!(MENU_LIST.for_total(total), MENU_LIST, "{total}");
    }
    assert!(SHORT.scroller(0, 5).is_some());
}

#[test]
fn a_scrolling_list_keeps_its_rows_clear_of_the_wide_bar() {
    let scroller = MENU_LIST.scroller(28, 13).unwrap();
    let rows = MENU_LIST.for_total(13);
    let (track, reach) = (scroller.track().unwrap(), scroller.reach().unwrap());
    assert_eq!(rows.row(0, 0).right() + BAR_GAP, track.x);
    assert_eq!((track.x, track.w, track.right()), (306, 12, BOTTOM.0 - 2));
    assert_eq!((track.y, track.h), (rows.area().y, rows.area().h));
    // 36 pixels from the edge, as high as the track.
    assert_eq!((reach.x, reach.right(), reach.y, reach.h), (284, BOTTOM.0, track.y, track.h));
    // The rows own the gap below the last one.
    assert_eq!((scroller.band().x, scroller.band().y, scroller.band().h), (0, MENU_LIST.top, 6 * 28));
}

#[test]
fn taps_land_on_part_rows_by_their_shift() {
    // Twelve pixels of the first listed row are hidden.
    let hit = |y: i32| MENU_LIST.hit(7, 12, 160, y);
    assert_eq!(hit(32), Some(Touch::Row(0)));
    assert_eq!(hit(47), Some(Touch::Row(0)));
    assert_eq!(hit(48), Some(Touch::Row(1)));
    assert_eq!(hit(199), Some(Touch::Row(6)));
    assert_eq!((hit(31), hit(200)), (None, None));
    // Unshifted, the last gap belongs to the sixth row.
    assert_eq!(MENU_LIST.hit(6, 0, 160, 199), Some(Touch::Row(5)));
    assert_eq!(MENU_LIST.row(1, 12).y, 32 + 28 - 12);
}
