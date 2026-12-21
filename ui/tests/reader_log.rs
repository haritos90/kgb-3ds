//! The log in the reader: lines arriving and leaving, colours.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::time::{Duration, Instant};

use support::samples::log::{LOG, TYPES, lines};
use support::*;
use ui::canvas::record;
use ui::model::*;
use ui::palette::{Theme, ThemePalette};
use ui::screens::{
    BOTTOM, LogBounds, LogRows, Point, Press, TOP, draw_bottom, draw_top, reader_window, redraw_bottom, redraw_top,
};
use ui::{Canvas, Language};

/// Where rows sit on top; the thumb is beside them.
const TOP_AREA: Area = (60, 32, 280, 208);
const PACE: ScrollPace = ScrollPace {
    frame: Duration::from_micros(16_667),
    step_most: Duration::from_millis(50),
    ramp_after: Duration::from_secs(1),
    ramp: Duration::from_secs(2),
};
/// The middle size, which the log opens in.
const WINDOW: Window = reader_window(ReaderSize::Medium);
/// Bounds the tests never reach, and small ones they do.
const ROOMY: LogBounds = LogBounds { lines: 4096, bytes: 1 << 20 };
const SMALL: LogBounds = LogBounds { lines: 50, bytes: 1 << 20 };

/// `count` lines of every type, long ones among them.
fn log(count: usize) -> LogRows {
    let mut rows = LogRows::default();
    more(&mut rows, count);
    rows
}

fn more(rows: &mut LogRows, count: usize) {
    let all: Vec<_> = LOG.iter().chain(TYPES).copied().cycle().take(count).collect();
    lines(&all).iter().for_each(|line| rows.push(line, Language::DEFAULT));
}

fn screens(rows: &LogRows, offset: i32) -> (TopScreen, BottomScreen) {
    let (above, below) = rows.views(offset);
    let top = TopScreen { body: Top::Reader(above), ..sample_top("reader-log-start") };
    (top, BottomScreen { body: Bottom::Reader(below), ..sample("reader-log-start") })
}

fn drawn(theme: Theme, (top, bottom): &(TopScreen, BottomScreen)) -> (Canvas, Canvas) {
    let (mut above, mut below) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
    above.set_palette(theme.palette());
    below.set_palette(theme.palette());
    draw_top(&mut above, top);
    draw_bottom(&mut below, bottom);
    (above, below)
}

/// Redraws `before` as `after`; whether only parts drew.
fn redrawn(before: &(TopScreen, BottomScreen), after: &(TopScreen, BottomScreen)) -> (Canvas, Canvas, bool) {
    let (mut above, mut below) = drawn(Theme::Dark, before);
    let is_partial = redraw_top(&mut above, &before.0, &after.0) && redraw_bottom(&mut below, &before.1, &after.1);
    (above, below, is_partial)
}

/// The scroll after `frames` frames of no input from `start`.
fn settle(scroll: &mut Scroll, total: usize, frames: u32, start: Instant) -> Vec<i32> {
    let steps = 1..=frames;
    steps
        .map(|i| {
            scroll.follow(&Steer::default(), (WINDOW, total), &PACE, start + PACE.frame * i);
            scroll.offset()
        })
        .collect()
}

#[test]
fn reading_in_the_middle_while_lines_arrive_changes_no_row() {
    let mut rows = log(60);
    let offset = 9 * WINDOW.pitch;
    let mut scroll = Scroll::default();
    scroll.set(offset);
    let before = screens(&rows, offset);
    let end = WINDOW.end(rows.total());
    more(&mut rows, 6);
    scroll.extend(end, WINDOW.end(rows.total()));
    assert_eq!((scroll.offset(), scroll.target()), (offset, None));
    let after = screens(&rows, scroll.offset());
    let (above, below, is_partial) = redrawn(&before, &after);
    assert!(is_partial, "no row is drawn again");
    let (old_above, old_below) = drawn(Theme::Dark, &before);
    assert!(pixels(&above, TOP_AREA) == pixels(&old_above, TOP_AREA), "the rows on top stay");
    assert!(below.pixels() == old_below.pixels(), "the touch screen stays");
    // Only the thumb shows the longer column, as drawn whole.
    let (whole, _) = drawn(Theme::Dark, &after);
    assert_eq!(above.pixels(), whole.pixels());
    assert!(pixels(&above, (345, 32, 3, 208)) != pixels(&old_above, (345, 32, 3, 208)), "the thumb moved");
}

#[test]
fn at_the_end_new_lines_glide_into_view() {
    let mut rows = log(60);
    let end = WINDOW.end(rows.total());
    let mut scroll = Scroll::default();
    scroll.set(end);
    more(&mut rows, 3);
    let new_end = WINDOW.end(rows.total());
    scroll.extend(end, new_end);
    let path = settle(&mut scroll, rows.total(), 30, Instant::now());
    assert!(path[0] > end && path[0] < new_end, "a glide, not a cut: {path:?}");
    assert!(path.windows(2).all(|pair| pair[1] >= pair[0]));
    assert_eq!(*path.last().unwrap(), new_end);
    // The newest line is the last on the touch screen.
    let (_, below) = rows.views(new_end);
    let newest = LOG.iter().chain(TYPES).cycle().take(63).last().unwrap().0;
    assert!(below.rows.rows.iter().any(|row| matches!(row, ReaderRow::Logged { time, .. } if time == newest)));
}

#[test]
fn a_short_log_fills_the_free_space() {
    let mut rows = log(3);
    let before = rows.total();
    more(&mut rows, 2);
    assert!(rows.total() > before && rows.total() < WINDOW.rows);
    let mut scroll = Scroll::default();
    scroll.extend(0, WINDOW.end(rows.total()));
    assert_eq!((scroll.offset(), scroll.target()), (0, None), "nothing to scroll");
    let (above, _) = rows.views(0);
    assert_eq!(above.rows.rows.len(), rows.total().min(13), "the new lines show where there was room");
}

#[test]
fn a_glide_or_a_drag_keeps_its_course_while_lines_arrive() {
    let mut rows = log(80);
    let start = Instant::now();
    let total = rows.total();
    let mut glide = Scroll::default();
    glide.set(64);
    glide.follow(&Steer { side: 1, ..Steer::default() }, (WINDOW, total), &PACE, start);
    let mut twin = glide.clone();
    let end = WINDOW.end(total);
    more(&mut rows, 5);
    glide.extend(end, WINDOW.end(rows.total()));
    let path = settle(&mut glide, rows.total(), 25, start);
    assert_eq!(path, settle(&mut twin, total, 25, start), "the page glide runs as before");
    // A dragging finger: rows follow as if nothing came.
    let quiet = screens(&log(80), 64).1;
    let busy = screens(&rows, 64).1;
    let drag = |second: &BottomScreen| {
        let mut press = Press::default();
        let at = |y| Some(Point { x: 160, y });
        let mut moves = vec![press.follow(Some(&quiet), Language::DEFAULT.locale(), at(150))];
        moves.push(press.follow(Some(&quiet), Language::DEFAULT.locale(), at(130)));
        moves.push(press.follow(Some(second), Language::DEFAULT.locale(), at(100)));
        moves
    };
    assert_eq!(drag(&busy), drag(&quiet));
}

#[test]
fn the_oldest_lines_leave_without_moving_the_view() {
    let mut rows = log(50);
    let mut scroll = Scroll::default();
    scroll.set(30 * WINDOW.pitch + 5);
    let before = screens(&rows, scroll.offset());
    more(&mut rows, 5);
    assert!(rows.trim(&mut scroll, SMALL), "lines above the view leave");
    assert!(scroll.offset() < 30 * WINDOW.pitch, "the place moved with them");
    let after = screens(&rows, scroll.offset());
    let (above, below, is_partial) = redrawn(&before, &after);
    assert!(is_partial);
    let (old_above, old_below) = drawn(Theme::Dark, &before);
    assert!(pixels(&above, TOP_AREA) == pixels(&old_above, TOP_AREA) && below.pixels() == old_below.pixels());
    // Lines in view stay until twice the bounds.
    let mut top = log(50);
    let mut at_top = Scroll::default();
    more(&mut top, 30);
    assert!(!top.trim(&mut at_top, SMALL) && !top.trim(&mut at_top, ROOMY));
    more(&mut top, 30);
    assert!(top.trim(&mut at_top, SMALL), "past twice the bounds they go");
}

#[test]
fn every_row_of_a_line_has_its_type_colour_and_the_time_is_quiet() {
    let tones = [Tone::Plain, Tone::Good, Tone::Warn, Tone::Bad];
    let long = ["/cias/Quarry Hunters 4 Ultimate (USA) (Rev 1) [Decrypted].cia", "1.9 GB 1.84 MB/s"];
    let line = |tone| LogLine {
        time: "14:30:05".into(),
        label: ui::Label::LogFileUploaded,
        values: long.iter().map(ToString::to_string).collect(),
        count: None,
        tone,
        is_console_only: false,
    };
    for theme in Theme::ALL {
        let colors = theme.palette();
        let mut rows = LogRows::default();
        tones.iter().for_each(|tone| rows.push(&line(*tone), Language::DEFAULT));
        let (above, _) = drawn(theme, &screens(&rows, 0));
        let (per_line, pitch) = (rows.total() / tones.len(), WINDOW.pitch);
        for (i, tone) in tones.iter().enumerate() {
            let ink = packed(colors.tone(*tone));
            for index in 0..per_line {
                let row = TOP_AREA.1 + ((i * per_line + index) as i32) * pitch;
                assert!(pixels(&above, (111, row, 229, pitch)).contains(&ink), "{theme:?} {tone:?} row {index}");
            }
            let time = pixels(&above, (60, TOP_AREA.1 + (i * per_line) as i32 * pitch, 48, pitch));
            assert!(time.contains(&packed(colors.muted_text)), "{theme:?} {tone:?}: the time is quiet");
        }
    }
}

#[test]
fn the_log_in_the_reader_draws_every_line_whole() {
    let rows = log(200);
    for offset in (0..=WINDOW.end(rows.total())).step_by(400) {
        record::start();
        drawn(Theme::Dark, &screens(&rows, offset));
        let lost = record::finish();
        assert!(lost.iter().all(|clip| clip.top < 0 || clip.bottom > BOTTOM.1), "{offset}: {lost:?}");
    }
}

#[test]
fn y_and_its_header_button_open_the_log_in_the_reader() {
    let page = sample("log");
    assert_eq!(touch(&page, 250, 14), Some(Touch::Key(Key::Y)));
    assert_eq!(touch(&page, 100, 14), None, "the title answers nothing");
    assert_eq!(touch(&page, 20, 10), Some(Touch::Key(Key::B)));
    let keys = sweep(&page, 180);
    assert!([Key::Up, Key::Down, Key::Left, Key::Right, Key::X].iter().all(|key| keys.contains(&Touch::Key(*key))));
}

#[test]
fn the_log_in_the_reader_drags_from_edge_to_edge() {
    let bottom_screen = sample("reader-log-mid");
    let Bottom::Reader(view) = &bottom_screen.body else { panic!() };
    let mut press = Press::default();
    let at = |y| Some(Point { x: 160, y });
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), at(230)), None);
    let moved = press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), at(10));
    assert_eq!(moved, Some(Touch::Scroll(view.offset + 220)));
}
