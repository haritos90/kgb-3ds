//! Non-blocking camera open, cancel and lifecycle serialization tests.

use std::sync::atomic::Ordering;

use server::failure::Failure;
use server::lock::LockExt;
use ui::Label;
use ui::model::Key;

use super::{LINK, asked, chooser, code_picture, is_chooser, is_scan_screen, unguarded, until_asked};
use crate::language;
use crate::nav::confirm::Ask;
use crate::nav::scan::{Scan, Stage};
use crate::nav::tests::answer;
use crate::tests::{Lens, wait_until};

fn wait_opening(lens: &Lens) {
    wait_until(|| lens.is_opening(), "worker never entered camera open");
}

#[test]
fn opening_the_camera_runs_off_thread_and_never_blocks_the_ui() {
    let main = std::thread::current().id();
    let mut bench = chooser("scan-async-open");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lens.open_pause.hold();
    bench.press(Key::A);
    assert!(bench.nav.scan.is_open(), "scan opens immediately in Opening stage");
    assert!(!bench.fake.lens.is_open(), "camera is still waiting off-thread");
    assert!(is_scan_screen(&mut bench));
    wait_opening(&bench.fake.lens);
    drop(held);
    wait_until(
        || {
            bench.screens();
            bench.fake.lens.is_open()
        },
        "camera never opened",
    );
    let threads = bench.fake.lens.open_threads();
    assert_eq!(threads.len(), 1);
    assert_ne!(threads[0], main, "camera opened off the main UI thread");
    // Once opened, scanning a QR code works end to end.
    bench.fake.lens.show(code_picture(LINK));
    assert_eq!(until_asked(&mut bench), "Install?");
    assert!(matches!(&bench.nav.ask, Some(Ask::InstallLinks { links }) if links == &[LINK]));
    assert!(!bench.fake.lens.is_open());
}

#[test]
fn cancelling_while_opening_returns_immediately_and_closes_the_camera() {
    let mut bench = chooser("scan-async-cancel");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lens.open_pause.hold();
    bench.press(Key::A);
    wait_opening(&bench.fake.lens);
    // Cancel on B while open_camera is blocked off-thread.
    bench.press(Key::B);
    assert!(!bench.nav.scan.is_open());
    assert!(is_chooser(&mut bench), "B returns to chooser immediately");
    drop(held);
    wait_until(|| bench.fake.lens.opens() == 1 && !bench.fake.lens.is_open(), "cancelled camera stayed open");
    assert_eq!(bench.fake.scan_spawns.load(Ordering::Acquire), 0, "cancelled open never spawns scan reader");
    assert!(!bench.nav.scan.is_open());
}

#[test]
fn an_opening_that_panics_is_reported_and_the_next_one_works() {
    let mut bench = chooser("scan-async-lost");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.fake.lens.is_broken.store(true, Ordering::Relaxed);
    bench.press(Key::A);
    bench.fake.workers.settle();
    assert_eq!(asked(&mut bench), Some(language::string(Label::PromptCannotScan)));
    assert_eq!(bench.logged(), format!("READ QR code: {}", Failure::CameraFailed.message(language::current())));
    bench.fake.lens.is_broken.store(false, Ordering::Relaxed);
    answer(&mut bench, Key::B);
    assert!(is_chooser(&mut bench));
    answer(&mut bench, Key::A);
    bench.fake.workers.settle();
    assert!(is_scan_screen(&mut bench) && bench.fake.lens.is_open());
}

#[test]
fn reopening_after_a_slow_cancel_serializes_off_thread() {
    let mut bench = chooser("scan-async-reopen");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lens.open_pause.hold();
    bench.press(Key::A);
    wait_opening(&bench.fake.lens);
    bench.press(Key::B);
    assert!(is_chooser(&mut bench));
    unguarded(&mut bench);
    bench.press(Key::A);
    assert!(bench.nav.scan.is_open());
    assert!(bench.nav.scan.lifecycle.try_locked().is_none(), "the first opening keeps the second out");
    drop(held);
    wait_until(
        || {
            bench.screens();
            let has_camera = |scan: &Scan| matches!(scan.stage, Stage::Looking { .. });
            bench.nav.scan.open.as_ref().is_some_and(has_camera) && bench.fake.lens.opens() == 2
        },
        "second scan never opened",
    );
    assert_eq!(bench.fake.lens.max_concurrent_opens(), 1, "camera opens are serialized");
    bench.press(Key::B);
    assert!(!bench.fake.lens.is_open());
}
