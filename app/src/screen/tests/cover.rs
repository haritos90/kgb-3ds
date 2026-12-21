//! Incremental Home cover transitions match covered screens.

use std::time::{Duration, Instant};

use server::config::{Pin, Settings};
use server::period::PICTURE_PACE;
use server::state::{Ask, Note, Watch};

use super::{Page, covered, draw, judging, watched};
use crate::mirror::Seen;
use crate::tests::glass::Recorder;
use crate::tests::{Bench, answered};

/// Draws, publishes one Home frame, and reads it back.
fn step(
    bench: &mut Bench,
    screens: &mut super::Screens,
    glass: &Recorder,
    page: &mut Page,
    (at, since): (Instant, u32),
) -> (server::mirror::Header, bool) {
    let state = bench.app.state.clone();
    bench.view.log.pull(&state);
    draw(screens, bench, glass);
    screens.publish(&state, Seen::default(), at, false);
    page.read(&state, since, screens)
}

#[test]
fn incremental_cover_transitions_for_home_log_and_nand_pin_match_covered_screen() {
    let settings = Settings {
        is_pin_enabled: false,
        is_nand_on: false,
        is_debug: true,
        nand_pin: Pin::parse("246810"),
        ..answered()
    };
    let mut bench = Bench::new("screen-cover-transitions", Some(&settings));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    let mut page = Page::new();
    let start = Instant::now();
    let mut tick = 0u32;
    let mut next_at = || {
        let at = start + PICTURE_PACE * tick;
        tick += 1;
        at
    };

    // Frame 0: uncovered Home with one public log line.
    state.log(Note::screenshot_saved(Duration::from_millis(5), &["/DCIM/a.bmp".into()]));
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), 0));
    assert!(header.flags.is_keyframe && is_same);
    assert!(screens.cover.is_none() && page.top == screens.top.pixels());
    let mut since = header.number;

    // None -> Some when a console-only log line arrives.
    state.log(Note::nand_pin("246 810"));
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same, "console-only arrival matches covered screen");
    assert!(screens.cover.is_some() && page.top != screens.top.pixels());
    since = header.number;

    // Scroll the console-only row off Home's nine rows.
    for row in 0..9 {
        state.log(Note::screenshot_saved(Duration::from_millis(5), &[format!("/DCIM/s{row}.bmp")]));
        let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
        assert!(!header.flags.is_keyframe && is_same, "scroll row {row}");
        let is_visible = row < 8;
        assert_eq!(screens.cover.is_some(), is_visible, "cover presence at row {row}");
        assert_eq!(page.top != screens.top.pixels(), is_visible, "mask difference at row {row}");
        since = header.number;
    }

    // None -> Some when NAND access turns on.
    state.edit_settings(|current| current.is_nand_on = true);
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same, "enabling NAND access matches covered screen");
    assert!(screens.cover.is_some() && page.top != screens.top.pixels());
    since = header.number;

    // Rotating the NAND PIN alone changes no covered pixel.
    let before_raw = screens.top.pixels().to_vec();
    state.edit_settings(|current| current.nand_pin = Pin::parse("975310"));
    bench.view.log.pull(&state);
    draw(&mut screens, &mut bench, &glass);
    assert!(screens.top.pixels() != before_raw.as_slice(), "raw canvas shows the new NAND PIN");
    assert!(page.top == covered(&screens), "covered screen stays identical after PIN rotation");
    screens.publish(&state, Seen::default(), next_at(), false);
    let ask = Ask { watcher: 1, since, until: Instant::now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Nothing), "no frame sent for identical cover");

    // Logging a NAND PIN covers both PIN and row.
    state.log(Note::nand_pin("975 310"));
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same, "new console-only log with NAND PIN");
    assert!(screens.cover.is_some() && page.top != screens.top.pixels());
    since = header.number;

    // Disabling NAND keeps the log cover while visible.
    state.edit_settings(|current| current.is_nand_on = false);
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same, "disabling NAND keeps log cover");
    assert!(screens.cover.is_some() && page.top != screens.top.pixels());
    since = header.number;

    for row in 0..9 {
        state.log(Note::screenshot_saved(Duration::from_millis(5), &[format!("/DCIM/t{row}.bmp")]));
        let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
        assert!(!header.flags.is_keyframe && is_same, "second scroll row {row}");
        since = header.number;
    }
    assert!(screens.cover.is_none() && page.top == screens.top.pixels());

    // None -> Some -> None for NAND PIN alone.
    state.edit_settings(|current| current.is_nand_on = true);
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same && screens.cover.is_some());
    since = header.number;

    state.edit_settings(|current| current.is_nand_on = false);
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same && screens.cover.is_none() && page.top == screens.top.pixels());
}
