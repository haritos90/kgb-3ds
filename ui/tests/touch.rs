//! Touch-screen lists: the bar, drags, glides, taps on the lift.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::time::{Duration, Instant};

use support::*;
use ui::Language;
use ui::model::*;
use ui::palette::{DARK, Theme, ThemePalette};
use ui::screens::{BOTTOM, Debounce, Point, Press, draw_bottom, redraw_bottom};

/// The bar's track beside six rows.
const TRACK: (i32, i32) = (32, 198);
/// The bar's middle, and its reach left of the bar.
const BAR_X: i32 = 312;
const REACH_X: i32 = 284;
/// A touch delay for the tests, and a vertical blank.
const DELAY: Duration = Duration::from_millis(500);
const FRAME: Duration = Duration::from_micros(16_667);

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

/// Each frame's action: the finger along `path`, then up.
fn run(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<Option<Touch>> {
    let mut press = Press::default();
    let frames = path.iter().map(|(x, y)| Some(at(*x, *y))).chain([None]);
    frames.map(|frame| press.follow(Some(bottom_screen), Language::DEFAULT.locale(), frame)).collect()
}

/// What a path does, quiet frames left out.
fn acts(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<Touch> {
    run(bottom_screen, path).into_iter().flatten().collect()
}

/// How far a menu has scrolled, in pixels.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn offset_of(bottom_screen: &BottomScreen) -> i32 {
    match &bottom_screen.body {
        Bottom::Menu(menu) => menu.rows.first as i32 * 28 + menu.shift,
        _ => panic!("no list"),
    }
}

/// What the frames after the lift do, until it rests.
fn after_lift(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<Touch> {
    let mut press = Press::default();
    for (x, y) in path {
        press.follow(Some(bottom_screen), Language::DEFAULT.locale(), Some(at(*x, *y)));
    }
    let lift = press.follow(Some(bottom_screen), Language::DEFAULT.locale(), None);
    assert_eq!(lift, None);
    std::iter::from_fn(|| press.follow(Some(bottom_screen), Language::DEFAULT.locale(), None)).take(100).collect()
}

#[test]
fn a_tap_acts_when_the_finger_lifts_on_what_it_pressed() {
    let bottom_screen = sample("settings");
    assert_eq!(run(&bottom_screen, &[(160, 128), (162, 131), (160, 129)]), [None, None, None, Some(Touch::Row(3))]);
    assert_eq!(acts(&bottom_screen, &[(20, 14)]), [Touch::Key(Key::B)]);
    assert_eq!(acts(&bottom_screen, &[(160, 188)]), [Touch::Row(5)]);
    assert_eq!(acts(&bottom_screen, &[(290, 220)]), [Touch::Tab(Tab::System)]);
    assert_eq!(acts(&sample("system"), &[(160, 45)]), [Touch::Row(0)]);
}

#[test]
fn sliding_off_or_moving_cancels_a_tap() {
    let bottom_screen = sample("system");
    // Fitting rows: off the row, or past the slop.
    assert_eq!(acts(&bottom_screen, &[(160, 58), (160, 62)]), []);
    assert_eq!(acts(&bottom_screen, &[(160, 45), (160, 85), (160, 45)]), []);
    // A button, and a drag that starts on the tabs.
    let settings = sample("settings");
    assert_eq!(acts(&settings, &[(20, 14), (30, 14)]), []);
    assert_eq!(acts(&settings, &[(160, 220), (160, 180), (160, 100)]), []);
    assert_eq!(acts(&settings, &[(160, 188), (163, 193)]), [Touch::Row(5)]);
}

#[test]
fn a_touched_tab_lights_and_opens_on_the_lift_unless_slid_off() {
    let bottom_screen = sample("settings");
    let follow =
        |press: &mut Press, at: Option<Point>| press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), at);
    let mut press = Press::default();
    assert_eq!(follow(&mut press, Some(at(30, 220))), None, "nothing on the press");
    assert_eq!(press.held(), Some(Held::Tab(Tab::Home)));
    assert_eq!(follow(&mut press, None), Some(Touch::Tab(Tab::Home)));
    assert_eq!(press.held(), None);
    // Past the slop it goes dark; the lift opens nothing.
    follow(&mut press, Some(at(30, 220)));
    assert_eq!(follow(&mut press, Some(at(90, 220))), None);
    assert_eq!(press.held(), None);
    assert_eq!(follow(&mut press, None), None);
}

#[test]
fn a_debounced_tab_stays_lit_until_the_delay_opens_it() {
    let (bottom_screen, start) = (sample("settings"), Instant::now());
    let (mut debounce, mut press) = (Debounce::default(), Press::default());
    let mut frame = |n: u32, reading: Option<Point>| {
        let finger = debounce.filter(reading, start + FRAME * n, DELAY);
        (press.follow_finger(Some(&bottom_screen), Language::DEFAULT.locale(), finger), press.held())
    };
    assert_eq!(frame(0, Some(at(132, 220))), (None, Some(Held::Tab(Tab::Titles))));
    // Lost first on frame 1; thirty frames later it lifts.
    for n in 1..31 {
        assert_eq!(frame(n, None), (None, Some(Held::Tab(Tab::Titles))), "frame {n}");
    }
    assert_eq!(frame(31, None), (Some(Touch::Tab(Tab::Titles)), None));
}

#[test]
fn a_finger_off_the_screen_ends_the_touch() {
    let bottom_screen = sample("settings");
    // Slid to the edge before the panel lost it.
    assert_eq!(acts(&bottom_screen, &[(20, 14), (0, 0)]), []);
    let mut press = Press::default();
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), Some(at(20, 14))), None);
    // Screens redrawn from scratch: the lift answers nothing.
    assert_eq!(press.follow(None, Language::DEFAULT.locale(), None), None);
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), Some(at(20, 14))), None);
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None), Some(Touch::Key(Key::B)));
}

#[test]
fn dragging_rows_moves_them_with_the_finger() {
    let bottom_screen = sample("settings");
    assert_eq!(offset_of(&bottom_screen), 532);
    let path = [(160, 100), (160, 95), (160, 72), (160, 60), (160, 44), (160, 100), (160, 239)];
    let scroll = |offset| Some(Touch::Scroll(offset));
    assert_eq!(
        run(&bottom_screen, &path),
        [None, None, scroll(560), scroll(572), scroll(588), scroll(532), scroll(393), None]
    );
    // A heading drags too; this page is at its end.
    let debug = sample("debug-pacing");
    assert_eq!(offset_of(&debug), 168);
    assert_eq!(acts(&debug, &[(160, 45), (160, 20)]), []);
    assert_eq!(acts(&debug, &[(160, 45), (160, 100)]), [Touch::Scroll(113)]);
}

#[test]
fn a_flick_glides_on_and_slows_to_a_stop() {
    let bottom_screen = sample("settings");
    // Up 12 pixels a frame, then lifted.
    let glide = after_lift(&bottom_screen, &[(160, 150), (160, 140), (160, 128), (160, 116), (160, 104), (160, 92)]);
    let offsets: Vec<i32> =
        glide.iter().map(|touch| if let Touch::Scroll(scroll) = touch { *scroll } else { -1 }).collect();
    assert!(offsets.len() > 5 && offsets.len() <= 32, "{offsets:?}");
    assert!(offsets.windows(2).all(|pair| pair[1] >= pair[0]), "{offsets:?}");
    assert!(offsets[0] > 534 && *offsets.last().unwrap() <= 700, "{offsets:?}");
    // A finger that stopped before lifting does not glide.
    assert_eq!(
        after_lift(&bottom_screen, &[(160, 150), (160, 120), (160, 120), (160, 120), (160, 120), (160, 120)]),
        []
    );
    // Down a long way: it stops at the top.
    let back = after_lift(&bottom_screen, &[(160, 35), (160, 85), (160, 135), (160, 185), (160, 235)]);
    assert_eq!(back.last(), Some(&Touch::Scroll(0)));
}

#[test]
fn a_press_or_a_new_screen_stops_a_glide() {
    let bottom_screen = sample("settings");
    let mut press = Press::default();
    let mut follow = |frame: Option<(i32, i32)>, screen: &BottomScreen| {
        press.follow(Some(screen), Language::DEFAULT.locale(), frame.map(|(x, y)| at(x, y)))
    };
    for y in [150, 130, 110, 90] {
        follow(Some((160, y)), &bottom_screen);
    }
    assert_eq!(follow(None, &bottom_screen), None);
    assert!(matches!(follow(None, &bottom_screen), Some(Touch::Scroll(_))));
    // The press stops it and taps nothing on the lift.
    assert_eq!(follow(Some((160, 100)), &bottom_screen), None);
    assert_eq!(follow(None, &bottom_screen), None);
    assert_eq!(follow(None, &bottom_screen), None);
    // Another page: the glide ends.
    let mut press = Press::default();
    for y in [150, 130, 110, 90] {
        press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), Some(at(160, y)));
    }
    press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None);
    assert_eq!(press.follow(Some(&sample("debug")), Language::DEFAULT.locale(), None), None);
    // A button stops it too.
    let mut press = Press::default();
    for y in [150, 130, 110, 90] {
        press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), Some(at(160, y)));
    }
    press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None);
    press.stop();
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None), None);
}

/// Each frame's action, the panel read under `delay`.
fn debounced(bottom_screen: &BottomScreen, readings: &[Option<(i32, i32)>], delay: Duration) -> Vec<Option<Touch>> {
    let (mut debounce, mut press, start) = (Debounce::default(), Press::default(), Instant::now());
    let mut follow = |frame: u32, reading: Option<(i32, i32)>| {
        let finger = debounce.filter(reading.map(|(x, y)| at(x, y)), start + FRAME * frame, delay);
        press.follow_finger(Some(bottom_screen), Language::DEFAULT.locale(), finger)
    };
    (0..).zip(readings).map(|(frame, reading)| follow(frame, *reading)).collect()
}

#[test]
fn a_flickering_tap_acts_once_where_it_was_as_the_delay_runs_out() {
    let (bottom_screen, row) = (sample("system"), Some((160, 45)));
    let readings = [vec![row; 2], vec![None; 5], vec![row; 2], vec![None; 40]].concat();
    let shown = debounced(&bottom_screen, &readings, DELAY);
    let acted: Vec<usize> = (0..shown.len()).filter(|frame| shown[*frame].is_some()).collect();
    // Last read on frame 8; thirty unread frames lift it.
    assert_eq!((acted, shown[39]), (vec![39], Some(Touch::Row(0))));
    let off: Vec<Touch> = debounced(&bottom_screen, &readings, Duration::ZERO).into_iter().flatten().collect();
    assert_eq!(off, [Touch::Row(0), Touch::Row(0)], "off: two taps");
}

#[test]
fn a_drag_that_loses_the_finger_goes_on_from_where_it_comes_back() {
    let bottom_screen = sample("settings");
    let drag = [(160, 100), (160, 95), (160, 72)].map(Some);
    let readings = [drag.to_vec(), vec![None; 3], vec![Some((160, 60)), Some((160, 44))], vec![None; 40]].concat();
    let shown = debounced(&bottom_screen, &readings, DELAY);
    let scroll = |offset| Some(Touch::Scroll(offset));
    assert_eq!(shown[..8], [None, None, scroll(560), None, None, None, scroll(572), scroll(588)]);
    // Still for the delay, then the flick's glide.
    assert!(shown[8..39].iter().all(Option::is_none), "{shown:?}");
    assert!(matches!(shown[39], Some(Touch::Scroll(offset)) if offset > 588), "{shown:?}");
}

#[test]
fn rows_of_a_list_that_fits_do_not_scroll() {
    let mut short = sample("system");
    if let Bottom::Menu(menu) = &mut short.body {
        menu.rows.rows.pop();
        menu.rows.total = menu.rows.rows.len();
    }
    // Below the last of five rows, nothing answers.
    assert_eq!(acts(&short, &[(160, 185)]), []);
    assert_eq!(acts(&sample("system"), &[(160, 185)]), [Touch::Row(5)]);
    let lists = ["system", "diag"].map(sample);
    for (i, bottom_screen) in lists.iter().chain([&short]).enumerate() {
        assert_eq!(acts(bottom_screen, &[(160, 150), (160, 60), (160, 40)]), [], "list {i}");
        assert_eq!(touch(bottom_screen, BAR_X, 45), Some(Touch::Row(0)), "list {i}");
    }
}

#[test]
fn the_bar_jumps_to_the_press_and_follows_the_finger() {
    let bottom_screen = sample("settings");
    let (top, bottom) = TRACK;
    assert_eq!(touch(&bottom_screen, BAR_X, top), Some(Touch::Scroll(0)));
    assert_eq!(touch(&bottom_screen, REACH_X, bottom - 1), Some(Touch::Scroll(1008)));
    // The thumb's middle is near where the list stands.
    assert_eq!(touch(&bottom_screen, BAR_X, 116), Some(Touch::Scroll(511)));
    let path = [(BAR_X, top), (BAR_X, top + 2), (100, 120), (40, 239), (160, 239)];
    let scroll = |offset| Some(Touch::Scroll(offset));
    assert_eq!(run(&bottom_screen, &path), [scroll(0), None, scroll(539), scroll(1008), None, None]);
    // A pixel past the thumb's middle: a small move.
    assert_eq!(acts(&bottom_screen, &[(BAR_X, 117)]), [Touch::Scroll(518)]);
    assert_eq!(acts(&sample("debug"), &[(BAR_X, bottom - 1), (BAR_X, top)]), [Touch::Scroll(168), Touch::Scroll(0)]);
}

#[test]
fn the_bar_takes_only_its_reach() {
    let bottom_screen = sample("settings");
    let (top, bottom) = TRACK;
    assert_eq!(touch(&bottom_screen, REACH_X - 1, 129), Some(Touch::Row(3)));
    assert!(matches!(touch(&bottom_screen, REACH_X, 129), Some(Touch::Scroll(_))));
    // Greyed NAND access and the heading leave the bar's reach.
    assert_eq!(touch(&bottom_screen, REACH_X, 45), Some(Touch::Scroll(7)));
    assert_eq!(touch(&bottom_screen, REACH_X, 73), Some(Touch::Scroll(206)));
    // A switch keeps its track.
    let switches = sample("settings-switch");
    assert_eq!(touch(&switches, REACH_X, 73), Some(Touch::Switch(1)));
    assert_eq!(touch(&switches, REACH_X, 100), Some(Touch::Scroll(398)));
    assert_eq!(touch(&bottom_screen, BAR_X, top - 1), None);
    assert_eq!(touch(&bottom_screen, BAR_X, bottom), Some(Touch::Row(5)));
}

#[test]
fn a_pop_up_over_a_list_keeps_the_touch() {
    let picker = sample("settings-date-list");
    // Six values: rows of 22 pixels from 51.
    assert_eq!(acts(&picker, &[(100, 106)]), [Touch::Row(2)]);
    // Neither the rows nor the bar behind it scroll.
    assert_eq!(acts(&picker, &[(100, 106), (100, 50)]), []);
    assert_eq!(acts(&picker, &[(BAR_X, 40), (BAR_X, 160)]), []);
    let prompt = sample("nand-enable");
    assert_eq!(acts(&prompt, &[(BAR_X, 40), (BAR_X, 190)]), []);
    assert_eq!(acts(&prompt, &[(160, 100), (160, 40)]), []);
}

#[test]
fn a_long_value_list_drags_and_takes_its_own_bar() {
    let zones = sample("clocks-zone-list");
    let Bottom::Clocks(page) = &zones.body else { panic!("not the Clocks page") };
    let offset = page.menu.picker.as_ref().unwrap().offset;
    assert_eq!(offset, 23 * 22);
    // Taps pick; drags scroll the values, not the page.
    assert_eq!(acts(&zones, &[(100, 56)]), [Touch::Row(23)]);
    assert_eq!(acts(&zones, &[(100, 120), (100, 100)]), [Touch::Scroll(offset + 20)]);
    assert!(matches!(acts(&zones, &[(296, 52)]).as_slice(), [Touch::Scroll(0)]));
    // Part rows answer by where they are drawn.
    let gliding = sample("clocks-zone-list-gliding");
    assert_eq!(touch(&gliding, 100, 52), Some(Touch::Row(23)));
    assert_eq!(touch(&gliding, 100, 51 + 13), Some(Touch::Row(24)));
}

#[test]
fn a_touch_that_lit_the_screens_does_nothing_more() {
    let bottom_screen = sample("settings");
    let mut press = Press::default();
    let follow = |press: &mut Press, frame: Option<(i32, i32)>| {
        press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), frame.map(|(x, y)| at(x, y)))
    };
    assert_eq!(follow(&mut press, Some((20, 14))), None);
    // The loop drops the touch that lit the screens.
    press.forget();
    let frames = [Some((20, 14)), Some((BAR_X, 40)), None, Some((20, 14)), None];
    let got: Vec<Option<Touch>> = frames.into_iter().map(|frame| follow(&mut press, frame)).collect();
    assert_eq!(got, [None, None, None, None, Some(Touch::Key(Key::B))]);
    // Dropped with no finger down, the next press counts.
    press.forget();
    let got: Vec<Option<Touch>> =
        [None, Some((20, 14)), None].into_iter().map(|point| follow(&mut press, point)).collect();
    assert_eq!(got, [None, None, Some(Touch::Key(Key::B))]);
}

#[test]
fn the_bar_stands_out_in_every_theme() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let mut canvas = ui::Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(theme.palette());
        draw_bottom(&mut canvas, &sample("settings"));
        // Twelve pixels wide: a faint track, a strong thumb.
        assert_plain(&canvas, (306, 40, 12, 14), colors.track);
        assert_plain(&canvas, (306, 112, 12, 12), colors.thumb);
        // The selected row ends four pixels left of it.
        assert_plain(&canvas, (299, 178, 3, 10), colors.selected_row);
        assert_plain(&canvas, (302, 178, 4, 10), colors.surface);
        assert_plain(&canvas, (318, 32, 2, 166), colors.surface);
    }
    // A list that fits: full rows, no bar.
    let canvas = bottom(&sample("system"));
    assert_plain(&canvas, (307, 38, 6, 14), DARK.selected_row);
    assert_plain(&canvas, (314, 32, 6, 166), DARK.surface);
}

#[test]
fn part_rows_stay_inside_the_list() {
    let canvas = bottom(&sample("settings-scrolled"));
    let plain = bottom(&sample("settings-switch"));
    // The header and the gap under the rows are untouched.
    assert_same(&canvas, &plain, (60, 0, 220, 32));
    assert_plain(&canvas, (0, 198, 302, 4), BG);
    // The part rows show their halves at both edges.
    assert!(pixels(&canvas, (14, 32, 120, 12)).iter().any(|pixel| *pixel != packed(BG)));
    assert!(pixels(&canvas, (14, 186, 120, 12)).iter().any(|pixel| *pixel != packed(BG)));
}

#[test]
fn a_scroll_frame_redraws_only_the_rows_and_matches_a_full_draw() {
    let pairs = [
        ("settings", "settings-scrolled"),
        ("settings-switch", "settings-undo"),
        ("debug-pacing", "debug-pause"),
        ("clocks-zone-list", "clocks-zone-list-gliding"),
    ];
    for (theme, (from, to)) in Theme::ALL.into_iter().flat_map(|each_theme| pairs.map(|pair| (each_theme, pair))) {
        let (shown, next) = (sample(from), sample(to));
        let mut canvas = ui::Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(theme.palette());
        draw_bottom(&mut canvas, &shown);
        assert!(redraw_bottom(&mut canvas, &shown, &next), "{from} to {to}");
        let mut full = ui::Canvas::new(BOTTOM.0, BOTTOM.1);
        full.set_palette(theme.palette());
        draw_bottom(&mut full, &next);
        assert!(canvas.pixels() == full.pixels(), "{from} to {to}");
    }
    // More than the rows changed: the whole screen is drawn.
    for (from, to) in [("settings", "settings-edited"), ("settings", "settings-date-list"), ("settings", "nand-enable")]
    {
        let mut canvas = bottom(&sample(from));
        assert!(!redraw_bottom(&mut canvas, &sample(from), &sample(to)), "{from} to {to}");
    }
}

#[test]
fn a_drag_on_the_log_page_scrolls_the_log_above() {
    // At the newest line: up does nothing, down goes back.
    let newest = sample("log");
    let end = (256 - 14) * 13;
    assert_eq!(acts(&newest, &[(160, 120), (160, 100)]), []);
    assert_eq!(acts(&newest, &[(160, 140), (160, 160)]), [Touch::Scroll(end - 20)]);
    // Line 120 and six pixels, thirteen pixels a line.
    let log = sample("log-scrolled");
    let offset = 120 * 13 + 6;
    assert_eq!(acts(&log, &[(160, 120), (160, 100)]), [Touch::Scroll(offset + 20)]);
    assert_eq!(acts(&log, &[(160, 60), (160, 30)]), [Touch::Scroll(offset + 30)]);
    // It glides on after a flick.
    let glide = after_lift(&log, &[(160, 150), (160, 140), (160, 128), (160, 116)]);
    assert!(
        glide.len() > 3 && glide.iter().all(|touch| matches!(touch, Touch::Scroll(scroll) if *scroll > offset)),
        "{glide:?}"
    );
    // Buttons still tap; a drag from them scrolls nothing.
    assert_eq!(acts(&log, &[(30, 180)]), [Touch::Key(Key::Up)]);
    assert_eq!(acts(&log, &[(30, 180), (30, 130)]), []);
    assert_eq!(acts(&log, &[(20, 14)]), [Touch::Key(Key::B)]);
    // An empty log does not move.
    assert_eq!(acts(&sample("log-empty"), &[(160, 120), (160, 60)]), []);
}

#[test]
fn part_log_lines_stay_inside_the_card() {
    let canvas = top(&sample_top("log-scrolled"));
    let rest = top(&sample_top("log"));
    // The status bar and the hint line are untouched.
    assert_same(&canvas, &rest, (0, 0, 400, 24));
    assert_same(&canvas, &rest, (0, 218, 400, 22));
    assert_plain(&canvas, (20, 25, 360, 4), PANEL);
    assert_plain(&canvas, (20, 215, 360, 1), PANEL);
}

#[test]
fn a_log_scroll_frame_moves_pixels_and_matches_a_full_draw() {
    use ui::model::{LogLines, Top, TopScreen};
    use ui::screens::{TOP, draw_top, redraw_top};
    let base = sample_top("log-scrolled");
    let Top::Log(lines) = &base.body else { panic!("no log") };
    // The view at `offset` pixels over the same thirty lines.
    let all: Vec<_> = lines.lines.rows.iter().cycle().take(30).cloned().collect();
    let at = |offset: i32| {
        let (first, shift) = ((offset / 13) as usize, offset % 13);
        let rows = all[first..first + 14 + usize::from(shift > 0)].to_vec();
        let list = List { rows, cursor: None, first: 100 + first, total: 256 };
        TopScreen { body: Top::Log(LogLines { lines: list, shift }), ..base.clone() }
    };
    for (theme, (from, to)) in Theme::ALL
        .into_iter()
        .flat_map(|each_theme| [(0, 5), (5, 31), (31, 13), (13, 0), (40, 41), (60, 3)].map(|pair| (each_theme, pair)))
    {
        let mut canvas = ui::Canvas::new(TOP.0, TOP.1);
        canvas.set_palette(theme.palette());
        draw_top(&mut canvas, &at(from));
        assert!(redraw_top(&mut canvas, &at(from), &at(to)), "{from} to {to}");
        let mut full = ui::Canvas::new(TOP.0, TOP.1);
        full.set_palette(theme.palette());
        draw_top(&mut full, &at(to));
        assert!(canvas.pixels() == full.pixels(), "{from} to {to}");
    }
    // A changed line or a short log: a full draw.
    let mut changed = at(13);
    if let Top::Log(log_lines) = &mut changed.body {
        log_lines.lines.rows[3].time = "00:00:00".into();
    }
    let mut canvas = top(&at(0));
    assert!(!redraw_top(&mut canvas, &at(0), &changed));
    assert!(!redraw_top(&mut canvas, &sample_top("log"), &sample_top("log-empty")));
}
