//! Incremental Home cover transitions match covered screens.

use std::time::Instant;

use server::config::Settings;
use server::lock::LockExt;
use server::period::PICTURE_PACE;
use server::state::{Ask, Watch};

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
fn homes_cover_comes_and_goes_with_the_nand_pin_and_never_moves_as_it_turns() {
    let settings = Settings { is_pin_enabled: false, is_nand_on: false, is_debug: true, ..answered() };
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

    // Frame 0: Home, uncovered.
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), 0));
    assert!(header.flags.is_keyframe && is_same);
    assert!(screens.cover.is_none() && page.top == screens.top.pixels());
    let mut since = header.number;

    // None -> Some when NAND access turns on.
    bench.fake.secret_offers.locked().extend([246_810]);
    state.edit_settings(|current| current.is_nand_on = true);
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same, "enabling NAND access matches covered screen");
    assert!(screens.cover.is_some() && page.top != screens.top.pixels());
    since = header.number;

    // The NAND PIN turning alone changes no covered pixel.
    let before_raw = screens.top.pixels().to_vec();
    bench.show_nand_pin("975310");
    bench.view.log.pull(&state);
    draw(&mut screens, &mut bench, &glass);
    assert!(screens.top.pixels() != before_raw.as_slice(), "raw canvas shows the new NAND PIN");
    assert!(page.top == covered(&screens), "covered screen stays identical once the PIN turned");
    screens.publish(&state, Seen::default(), next_at(), false);
    let ask = Ask { watcher: 1, since, until: Instant::now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Nothing), "no frame sent for identical cover");

    // Some -> None when it turns off.
    state.edit_settings(|current| current.is_nand_on = false);
    let (header, is_same) = step(&mut bench, &mut screens, &glass, &mut page, (next_at(), since));
    assert!(!header.flags.is_keyframe && is_same && screens.cover.is_none() && page.top == screens.top.pixels());
}
