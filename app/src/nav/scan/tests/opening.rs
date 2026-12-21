//! Non-blocking camera open, cancel and lifecycle serialization tests.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ui::model::Key;

use super::{LINK, chooser, code_picture, is_chooser, is_scan_screen, unguarded, until_asked};
use crate::nav::confirm::Ask;
use crate::tests::Lens;

const LIMIT: Duration = Duration::from_secs(5);

fn wait_until(mut ready: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_opening(lens: &Lens) {
    wait_until(|| lens.is_opening(), "worker never entered camera open");
}

#[test]
fn opening_the_camera_runs_off_thread_and_never_blocks_the_ui() {
    let main = std::thread::current().id();
    let mut bench = chooser("scan-async-open");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lens.open_pause.clone();
    let held = pause.lock().unwrap();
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
    let pause = bench.fake.lens.open_pause.clone();
    let held = pause.lock().unwrap();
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
fn reopening_after_a_slow_cancel_serializes_off_thread() {
    let mut bench = chooser("scan-async-reopen");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lens.open_pause.clone();
    let held = pause.lock().unwrap();
    bench.press(Key::A);
    wait_opening(&bench.fake.lens);
    bench.press(Key::B);
    assert!(is_chooser(&mut bench));
    unguarded(&mut bench);
    bench.press(Key::A);
    assert!(bench.nav.scan.is_open());
    std::thread::sleep(Duration::from_millis(25));
    drop(held);
    wait_until(
        || {
            bench.screens();
            bench.fake.lens.is_open() && bench.fake.lens.opens() == 2
        },
        "second scan never opened",
    );
    assert_eq!(bench.fake.lens.max_concurrent_opens(), 1, "camera opens are serialized");
    bench.press(Key::B);
    assert!(!bench.fake.lens.is_open());
}
