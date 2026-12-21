//! The reader's position bar: thick, pressed and dragged sideways.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Language;
use ui::model::*;
use ui::palette::{DARK, Theme, ThemePalette};
use ui::screens::{BOTTOM, Point, Press, TEXT_WINDOW, draw_bottom};

/// The bar's track.
const TRACK: (i32, i32, i32, i32) = (18, 102, 284, 12);
const REACH_Y: i32 = 92;
const MIDDLE_Y: i32 = 108;

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

/// Each frame's action: the finger along `path`, then up.
fn run(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<Option<Touch>> {
    let mut press = Press::default();
    let frames = path.iter().map(|(x, y)| Some(at(*x, *y))).chain([None]);
    frames.map(|frame| press.follow(Some(bottom_screen), Language::DEFAULT.locale(), frame)).collect()
}

fn acts(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<Touch> {
    run(bottom_screen, path).into_iter().flatten().collect()
}

fn end() -> i32 {
    TEXT_WINDOW.end(4096)
}

#[test]
fn the_bar_is_twice_as_thick() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let mut canvas = ui::Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(theme.palette());
        draw_bottom(&mut canvas, &sample("browse-text-cut"));
        // The thumb, then the faint track.
        assert_plain(&canvas, (TRACK.0 + 5, TRACK.1 + 5, 2, 2), colors.thumb);
        assert_plain(&canvas, (TRACK.0 + 100, TRACK.1, 100, TRACK.3), colors.track);
        assert_plain(&canvas, (TRACK.0 + 100, TRACK.1 - 2, 100, 2), colors.panel);
        assert_plain(&canvas, (TRACK.0 + 100, TRACK.1 + TRACK.3, 100, 2), colors.panel);
    }
}

#[test]
fn a_press_jumps_and_a_drag_follows_the_finger_along_the_bar() {
    let bottom_screen = sample("browse-text-cut");
    let acts = acts(&bottom_screen, &[(160, MIDDLE_Y), (100, MIDDLE_Y), (30, 200), (0, 20), (319, MIDDLE_Y)]);
    let offsets: Vec<i32> =
        acts.iter().map(|touch| if let Touch::Scroll(scroll) = touch { *scroll } else { -1 }).collect();
    assert_eq!(offsets.len(), 5, "{acts:?}");
    assert!(offsets.iter().all(|offset| *offset >= 0));
    // Left is earlier, right is later.
    assert!(offsets[0] > offsets[1] && offsets[1] > offsets[2]);
    assert_eq!((offsets[3], offsets[4]), (0, end()));
    assert!((offsets[0] - end() / 2).abs() < end() / 20, "{}", offsets[0]);
}

#[test]
fn the_strip_around_the_bar_takes_a_press_and_the_rest_does_not() {
    let bottom_screen = sample("browse-text-cut");
    for y in [REACH_Y, 100, 120, 131] {
        assert!(matches!(touch(&bottom_screen, 160, y), Some(Touch::Scroll(_))), "{y}");
    }
    for y in [60, 88, 132, 150] {
        assert!(!matches!(touch(&bottom_screen, 160, y), Some(Touch::Scroll(_))), "{y}");
    }
    // A drag on the card elsewhere moves nothing.
    assert!(acts(&bottom_screen, &[(160, 60), (160, 40), (100, 40)]).is_empty());
}

#[test]
fn a_lift_ends_the_drag_and_nothing_glides() {
    let bottom_screen = sample("browse-text-cut");
    let frames = run(&bottom_screen, &[(160, MIDDLE_Y), (120, MIDDLE_Y)]);
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[2], None);
    let mut press = Press::default();
    press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), Some(at(160, MIDDLE_Y)));
    press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None);
    for _ in 0..4 {
        assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None), None);
    }
}

#[test]
fn a_text_that_fits_has_no_bar() {
    let bottom_screen = sample("browse-text-loading");
    assert_eq!(touch(&bottom_screen, 160, MIDDLE_Y), None);
    assert!(acts(&bottom_screen, &[(160, MIDDLE_Y), (100, MIDDLE_Y)]).is_empty());
}

#[test]
fn the_buttons_below_the_bar_still_answer() {
    let bottom_screen = sample("browse-text-cut");
    assert_eq!(touch(&bottom_screen, 20, 10), Some(Touch::Key(Key::B)));
    assert!(matches!(touch(&bottom_screen, 40, 190), Some(Touch::Key(_))));
}

#[test]
fn the_thumb_follows_the_offset_in_pixels() {
    let at = |offset: i32| {
        let mut bottom_screen = sample("browse-text-cut");
        if let Bottom::Pager(pager) = &mut bottom_screen.body {
            pager.first = (offset / TEXT_WINDOW.pitch) as usize;
            pager.shift = offset % TEXT_WINDOW.pitch;
        }
        bottom(&bottom_screen)
    };
    let (start, middle, last) = (at(0), at(end() / 2), at(end()));
    let thumb_at = |canvas: &ui::Canvas, x: i32| pixels(canvas, (x, TRACK.1 + 5, 2, 2)) == vec![packed(DARK.thumb); 4];
    assert!(thumb_at(&start, TRACK.0 + 5) && !thumb_at(&start, 158));
    assert!(thumb_at(&middle, 158) && !thumb_at(&middle, TRACK.0 + 5));
    assert!(thumb_at(&last, TRACK.0 + TRACK.2 - 7));
}

#[test]
fn part_rows_stay_inside_the_page() {
    let (part, whole) = (top(&sample_top("browse-text-part")), top(&sample_top("browse-text")));
    assert_same(&part, &whole, (0, 0, 400, 24));
    // The page's padding stays bare.
    assert_same(&part, &whole, (8, 24, 384, 6));
    assert_same(&part, &whole, (8, 216, 384, 4));
    assert!(pixels(&part, (16, 30, 360, 6)).iter().any(|pixel| *pixel != packed(PANEL)));
}

#[test]
fn y_and_its_header_button_open_the_reader() {
    let bottom_screen = sample("browse-text-cut");
    let Bottom::Pager(pager) = &bottom_screen.body else { panic!() };
    assert_eq!(pager.header.as_ref().map(|own| own.key), Some(Key::Y));
    // The button sits at the right; the title answers nothing.
    assert_eq!(touch(&bottom_screen, 250, 14), Some(Touch::Key(Key::Y)));
    assert_eq!(touch(&bottom_screen, 100, 14), None);
    assert_eq!(touch(&bottom_screen, 20, 10), Some(Touch::Key(Key::B)));
    // A crash dump has no such button.
    assert_eq!(touch(&sample("browse-dump"), 250, 14), None);
}
