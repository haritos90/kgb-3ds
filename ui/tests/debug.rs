//! The Debug page: the Pacing label and the value lists.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::{Bottom, BottomScreen, Key, Touch};
use ui::palette::DARK;
use ui::screens::{BOTTOM, draw_bottom};
use ui::{Canvas, Language};

/// Pause rows: 22 pixels each from 51, second value first.
fn pause_row(i: i32) -> Area {
    (22, 51 + (i - 1) * 22, 264, 20)
}

fn with_default(default: Option<usize>) -> BottomScreen {
    let mut bottom_screen = sample("debug-pause-list");
    if let Bottom::Menu(menu) = &mut bottom_screen.body {
        menu.picker.as_mut().unwrap().default = default;
    }
    bottom_screen
}

#[test]
fn the_pacing_label_answers_nothing_and_the_rows_below_keep_their_index() {
    let page = sample("debug-pacing");
    // The label is the first row.
    assert_eq!(touch(&page, 160, 45), None);
    assert_eq!(touch(&page, 20, 33), None);
    assert_eq!(touch(&page, 160, 73), Some(Touch::Row(1)));
    assert_eq!(touch(&page, 160, 101), Some(Touch::Row(2)));
    assert_eq!(touch(&page, 160, 185), Some(Touch::Row(5)));
    assert_eq!(touch(&page, 20, 14), Some(Touch::Key(Key::B)));
    let top = sample("debug");
    assert_eq!(touch(&top, 160, 45), Some(Touch::Row(0)));
    // Five pages and Screenshot come before the label.
    assert_eq!(touch(&top, 160, 157), Some(Touch::Row(4)));
    assert_eq!(touch(&top, 160, 185), Some(Touch::Row(5)));
}

#[test]
fn a_value_list_takes_taps_on_its_rows_and_its_back_button() {
    for name in ["debug-read-size", "debug-socket-buffer"] {
        let bottom_screen = sample(name);
        assert_eq!(touch(&bottom_screen, 160, 62), Some(Touch::Row(0)), "{name}");
        assert_eq!(touch(&bottom_screen, 160, 106), Some(Touch::Row(2)), "{name}");
        assert_eq!(touch(&bottom_screen, 270, 40), Some(Touch::Key(Key::B)), "{name}");
        // The tabs behind the list stay dark to taps.
        assert_eq!(touch(&bottom_screen, 32, 221), None, "{name}");
    }
}

#[test]
fn the_list_marks_the_value_in_use() {
    let open = bottom(&sample("debug-read-size"));
    let closed = bottom(&sample("debug-pacing"));
    assert_ne!(pixels(&open, (16, 13, 288, 180)), pixels(&closed, (16, 13, 288, 180)));
}

#[test]
fn the_widest_storage_figures_keep_to_their_columns() {
    let wide = top(&sample_top("diag-storage-wide"));
    let plain = top(&sample_top("diag-storage"));
    // The card ends at 392; nothing crosses it.
    assert_eq!(pixels(&wide, (392, 24, 8, 192)), pixels(&plain, (392, 24, 8, 192)));
    // The gaps between columns stay empty.
    for x in [112, 206, 296] {
        assert_plain(&wide, (x, 78, 10, 70), DARK.panel);
    }
}

#[test]
fn the_debug_page_has_no_nand_rows() {
    // Five pages, two actions, the Pacing label, then five values.
    let bottom_screen = sample("debug");
    let Bottom::Menu(menu) = &bottom_screen.body else { panic!("no menu") };
    assert_eq!(menu.rows.total, 13);
    assert!(menu.rows.rows.iter().all(|row| !row.name.contains("NAND")));
}

#[test]
fn only_the_default_value_carries_its_note_in_every_language() {
    let bottom_screen = sample("debug-pause-list");
    let Bottom::Menu(menu) = &bottom_screen.body else { panic!("no menu") };
    let picker = menu.picker.as_ref().unwrap();
    assert_eq!(picker.default.map(|i| picker.options[i].as_str()), Some("4 ms"));
    for language in Language::ALL {
        let draw = |bottom_screen: &BottomScreen| {
            let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
            canvas.set_language(language);
            draw_bottom(&mut canvas, bottom_screen);
            canvas
        };
        let (flagged, plain, moved) = (draw(&bottom_screen), draw(&with_default(None)), draw(&with_default(Some(5))));
        assert_ne!(pixels(&flagged, pause_row(3)), pixels(&plain, pause_row(3)));
        assert_ne!(pixels(&moved, pause_row(5)), pixels(&plain, pause_row(5)));
        // Every other row is drawn alike.
        for i in [1, 2, 4, 6] {
            assert_same(&flagged, &plain, pause_row(i));
            assert_same(&moved, &plain, pause_row(i));
        }
        assert_same(&flagged, &plain, pause_row(5));
    }
}

#[test]
fn a_long_value_list_opens_on_the_value_in_use_and_scrolls() {
    let bottom_screen = sample("debug-pause-list");
    // Eight pauses, six shown from the second.
    assert_eq!(touch(&bottom_screen, 100, 55), Some(Touch::Row(1)));
    assert_eq!(touch(&bottom_screen, 100, 55 + 2 * 22), Some(Touch::Row(3)));
    assert_eq!(touch(&bottom_screen, 100, 55 + 5 * 22), Some(Touch::Row(6)));
    assert!(matches!(touch(&bottom_screen, 296, 60), Some(Touch::Scroll(0))));
}
