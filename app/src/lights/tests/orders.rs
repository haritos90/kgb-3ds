//! Orders of the backlight that fail later.

use std::io;

use server::config::Settings;
use server::state::Note;

use super::{Bench, FACE_KEY, NO_INPUT, SERVING_UNDER_LID};

#[test]
fn a_failed_backlight_call_is_logged_and_dark_screens_stay_dark() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.fails = true;
    bench.lights.light(&mut bench.console, false);
    let failed = io::Error::from(io::ErrorKind::Other);
    assert!(!bench.has_logged(&Note::screens_off_failed(&failed)), "the answer comes later");
    bench.frame(NO_INPUT, None);
    assert!(bench.lights.is_lit() && bench.has_logged(&Note::screens_off_failed(&failed)));
    // Dark screens that did not come on stay dark, too.
    bench.console.fails = false;
    bench.lights.light(&mut bench.console, false);
    bench.frame(NO_INPUT, None);
    bench.console.fails = true;
    bench.frame(FACE_KEY, None);
    bench.frame(NO_INPUT, None);
    assert!(bench.lights.is_dark() && bench.has_logged(&Note::screens_on_failed(&failed)));
}

#[test]
fn a_lid_order_that_fails_is_made_again_until_it_holds() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    (bench.console.lid_open, bench.console.fails) = (false, true);
    bench.frames(3);
    assert_eq!(bench.console.asked(), [false; 3]);
    let failed = io::Error::from(io::ErrorKind::Other);
    assert!(bench.console.lit && !bench.has_logged(&Note::screens_off_failed(&failed)));
    bench.console.fails = false;
    bench.frames(3);
    assert_eq!(bench.console.asked(), [false; 4]);
    assert!(bench.lights.is_under_lid() && !bench.console.lit);
}

#[test]
fn orders_of_one_frame_fail_together() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    // Dark by choice, and the lid closes, before any answer.
    (bench.console.lid_open, bench.console.fails) = (false, true);
    bench.darken();
    let now = bench.console.now;
    bench.lights.guard_work(&mut bench.console, SERVING_UNDER_LID, now);
    assert!(bench.lights.is_dark() && bench.lights.is_under_lid());
    bench.console.lid_open = true;
    bench.frame(NO_INPUT, None);
    assert!(bench.lights.is_lit() && bench.console.lit, "as the console still shows");
}
