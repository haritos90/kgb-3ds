//! The Clocks page: its readings, its arrows and its sheets.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::mix;
use ui::model::{Bottom, BottomScreen, Key, Step, Touch};
use ui::palette::{DARK, Palette};
use ui::screens::{BOTTOM, draw_bottom};

const SHEETS: [&str; 7] = [
    "clocks-system",
    "clocks-hardware",
    "clocks-sync",
    "clocks-offset",
    "clocks-offset-wide",
    "clocks-wide",
    "clocks-zone",
];

fn key(key: Key) -> Touch {
    Touch::Key(key)
}

fn step(at: usize, by: i32) -> Touch {
    Touch::Step(Step { at, by })
}

fn drawn(bottom_screen: &BottomScreen, palette: &'static Palette) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(palette);
    draw_bottom(&mut canvas, bottom_screen);
    canvas
}

#[test]
fn the_offset_warns_and_network_time_succeeds() {
    let checked = top(&sample_top("clocks"));
    // Rows sit 16 pixels apart from 56.
    let row = |i: i32| (240, 56 + 16 * i, 140, 16);
    assert!(pixels(&checked, row(2)).contains(&packed(DARK.warning)));
    assert!(pixels(&checked, row(3)).contains(&packed(DARK.success)));
    assert!(!pixels(&checked, row(0)).contains(&packed(DARK.warning)));
    let before = top(&sample_top("clocks-before"));
    assert!(!pixels(&before, row(3)).contains(&packed(DARK.success)));
    let synced = top(&sample_top("clocks-synced"));
    assert!(!pixels(&synced, row(2)).contains(&packed(DARK.warning)));
}

#[test]
fn the_time_zone_is_a_row_whose_value_opens_its_list() {
    let page = sample("clocks");
    assert_eq!(sweep(&page, 73), [Touch::Row(1)]);
    assert_eq!(sweep(&page, 45), [Touch::Row(0)]);
    assert_eq!(touch(&page, 20, 14), Some(key(Key::B)));
    // Selected, the zone is a pill.
    let mut selected = page.clone();
    if let Bottom::Clocks(clocks) = &mut selected.body {
        clocks.menu.rows.cursor = Some(1);
    }
    assert_ne!(pixels(&bottom(&page), (150, 62, 164, 22)), pixels(&bottom(&selected), (150, 62, 164, 22)));
    assert_eq!(sweep(&selected, 73), [Touch::Row(1)]);
}

#[test]
fn set_sheets_answer_with_back_and_set() {
    for name in ["clocks-system", "clocks-hardware", "clocks-wide"] {
        let bottom_screen = sample(name);
        assert_eq!(
            (touch(&bottom_screen, 93, 125), touch(&bottom_screen, 226, 125)),
            (Some(key(Key::B)), Some(key(Key::Y))),
            "{name}"
        );
        // The row ends at 106; the buttons start at 110.
        assert_eq!(
            (touch(&bottom_screen, 93, 108), touch(&bottom_screen, 93, 111)),
            (None, Some(key(Key::B))),
            "{name}"
        );
        // The row, the gap and the outside answer nothing.
        for (x, y) in [(160, 98), (160, 125), (160, 160), (10, 100), (160, 221), (310, 14), (20, 14)] {
            assert_eq!(touch(&bottom_screen, x, y), None, "{name} at {x}, {y}");
        }
    }
}

#[test]
fn the_sync_sheet_pairs_its_choices() {
    let bottom_screen = sample("clocks-sync");
    assert_eq!(
        (touch(&bottom_screen, 93, 118), touch(&bottom_screen, 226, 118), touch(&bottom_screen, 160, 154)),
        (Some(key(Key::X)), Some(key(Key::Y)), Some(key(Key::B)))
    );
    assert_eq!(touch(&bottom_screen, 160, 118), None);
    assert_eq!(touch(&bottom_screen, 160, 70), None);
}

#[test]
fn the_offset_editor_steps_and_picks_fields_by_touch() {
    let bottom_screen = sample("clocks-offset");
    assert_eq!(touch(&bottom_screen, 136, 54), Some(step(1, 1)));
    assert_eq!(touch(&bottom_screen, 88, 104), Some(step(0, -1)));
    assert_eq!(touch(&bottom_screen, 232, 121), Some(step(3, -1)));
    assert_eq!(touch(&bottom_screen, 184, 79), Some(Touch::Row(2)));
    assert_eq!(
        (touch(&bottom_screen, 93, 167), touch(&bottom_screen, 226, 167)),
        (Some(key(Key::B)), Some(key(Key::Y)))
    );
    assert_eq!(touch(&bottom_screen, 160, 140), None);
    assert_eq!(touch(&bottom_screen, 40, 79), None);
    // A five-digit hour widens its own field only.
    let wide = sample("clocks-offset-wide");
    assert_eq!((touch(&wide, 115, 79), touch(&wide, 240, 54)), (Some(Touch::Row(1)), Some(step(3, 1))));
}

#[test]
fn sheets_cover_the_tabs_and_keep_inside_their_padding() {
    let open = bottom(&sample("clocks-system"));
    let closed = bottom(&sample("clocks"));
    assert_ne!(pixels(&open, (0, 206, 320, 34)), pixels(&closed, (0, 206, 320, 34)));
    for name in SHEETS.iter().filter(|name| **name != "clocks-zone") {
        let canvas = bottom(&sample(name));
        // Inside the sheet's lit and shaded edges.
        assert_plain(&canvas, (17, 70, 13, 60), DARK.sheet);
        assert_plain(&canvas, (290, 70, 13, 60), DARK.sheet);
    }
}

/// Whether the pixel shows `fill` or its pattern.
fn is_face(canvas: &Canvas, (x, y): (i32, i32), palette: &Palette, fill: u32) -> bool {
    let line = mix(fill, palette.bevel_shade, palette.pattern_share);
    [packed(fill), packed(line)].contains(&canvas.pixel(x, y))
}

#[test]
fn the_choice_to_make_takes_the_primary_face_in_every_theme() {
    for palette in palettes() {
        let set = drawn(&sample("clocks-system"), palette);
        assert!(
            is_face(&set, (31, 125), palette, palette.quiet_button)
                && is_face(&set, (164, 125), palette, palette.primary)
        );
        let sync = drawn(&sample("clocks-sync"), palette);
        assert!(
            is_face(&sync, (31, 118), palette, palette.quiet_button)
                && is_face(&sync, (164, 118), palette, palette.primary)
        );
        let offset = drawn(&sample("clocks-offset"), palette);
        // The picked field wears the cursor's ring.
        assert_eq!((offset.pixel(115, 79), offset.pixel(157, 79)), (packed(palette.cursor), packed(palette.cursor)));
        assert_ne!(offset.pixel(67, 79), packed(palette.cursor));
    }
}
