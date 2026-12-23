use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::clock::Reading;
use server::config::Settings;
use server::lock::LockExt;
use ui::model::{Key, Tab, Top, Touch};

use crate::language;
use crate::period::CLOCKS_REFRESH;
use crate::tests::{Bench, answered};

fn open_clocks(name: &str, reading: Reading) -> Bench {
    let settings = Settings { is_debug: true, ..answered() };
    let mut bench = Bench::new(name, Some(&settings));
    *bench.fake.clocks.locked() = Some(reading);
    bench.tap(Touch::Tab(Tab::System));
    // Debug is the last row of the System menu.
    bench.press(Key::Up);
    bench.press(Key::A);
    for _ in 0..crate::nav::diag::ROWS.len() {
        bench.press(Key::Down);
    }
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.press(Key::A);
    bench
}

fn hardware_value(bench: &mut Bench) -> String {
    let (top, _) = bench.screens();
    let Top::Readings(readings) = top.body else { panic!("not Readings") };
    readings.rows[1].value.clone()
}

fn wait_reads(bench: &mut Bench, wanted: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let shown = hardware_value(bench);
        if bench.fake.clock_reads.locked().len() >= wanted
            && bench.nav.system.clocks.reading.is_free()
            && shown != language::UNKNOWN
        {
            return;
        }
        assert!(Instant::now() < deadline, "clocks read never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn clocks_reads_off_thread_and_renders_from_cache() {
    let reading = Reading::new(1_700_000_000_000, 1_700_000_005_000, Some(-5_000));
    let mut bench = open_clocks("clocks-off-thread", reading);
    let main = std::thread::current().id();
    let held = bench.fake.lane_pause.clone();
    let pause = held.locked();
    let began = Instant::now();
    assert_eq!(hardware_value(&mut bench), language::UNKNOWN);
    assert!(began.elapsed() < Duration::from_millis(50), "clocks frame waited {:?}", began.elapsed());
    assert!(bench.fake.clock_reads.locked().is_empty());
    drop(pause);
    wait_reads(&mut bench, 1);
    assert_ne!(hardware_value(&mut bench), language::UNKNOWN);
    assert_eq!(bench.fake.clock_reads.locked().len(), 1);
    assert!(bench.fake.clock_reads.locked().iter().all(|id| *id != main));
    // Within CLOCKS_REFRESH, screens draw from the cached reading.
    bench.screens();
    assert_eq!(bench.fake.clock_reads.locked().len(), 1);
    // Past CLOCKS_REFRESH, a fresh off-thread read starts.
    bench.nav.system.clocks.last_read = Instant::now().checked_sub(CLOCKS_REFRESH);
    wait_reads(&mut bench, 2);
    assert!(bench.fake.clock_reads.locked().iter().all(|id| *id != main));
}

#[test]
fn clocks_change_and_post_change_refresh_both_run_off_thread() {
    let reading = Reading::new(1_700_000_000_000, 1_700_000_005_000, Some(-5_000));
    let mut bench = open_clocks("clocks-change-off-thread", reading);
    let main = std::thread::current().id();
    wait_reads(&mut bench, 1);
    // Sync is the last row of Clocks.
    bench.press(Key::Up);
    bench.press(Key::A);
    bench.screens();
    let held = bench.fake.lane_pause.clone();
    let pause = held.locked();
    let began = Instant::now();
    bench.press(Key::Y);
    assert!(began.elapsed() < Duration::from_millis(50), "clock action waited {:?}", began.elapsed());
    assert_eq!(bench.fake.clock_reads.locked().len(), 1, "action did not read on main thread");
    drop(pause);
    // Change reads to plan, then triggers a refresh read.
    wait_reads(&mut bench, 3);
    assert!(bench.fake.clock_reads.locked().iter().all(|id| *id != main));
}

/// Finishes a reading that no screen has taken yet.
fn finish_read(bench: &mut Bench) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.system.clocks.reading.has_result() {
        assert!(Instant::now() < deadline, "clock read lane never finished");
        if bench.nav.system.clocks.reading.is_free() {
            bench.nav.system.clocks.last_read = Instant::now().checked_sub(CLOCKS_REFRESH);
            // Held, so that the same call cannot take it.
            let pause = bench.fake.lane_pause.clone();
            let _held = pause.locked();
            bench.screens();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn stale_clock_reading_is_discarded_after_open_and_change() {
    let stale = Reading::new(1_700_000_000_000, 1_700_000_005_000, Some(-5_000));
    let reopened = Reading::new(1_700_010_000_000, 1_700_010_005_000, Some(-5_000));
    let changed = Reading::new(1_700_020_000_000, 1_700_020_000_000, Some(0));
    let mut bench = open_clocks("clocks-stale-discard", stale);

    finish_read(&mut bench);
    *bench.fake.clocks.locked() = Some(reopened);
    bench.press(Key::B);
    bench.press(Key::A);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    assert_eq!(hardware_value(&mut bench), language::UNKNOWN);
    assert!(bench.nav.system.clocks.sampled.is_none());
    drop(held);
    wait_reads(&mut bench, 2);
    assert_eq!(bench.nav.system.clocks.sampled.unwrap().reading, reopened);

    // Queue a stale read before Sync completes.
    bench.press(Key::Up);
    bench.press(Key::A);
    bench.screens();
    *bench.fake.clocks.locked() = Some(stale);
    finish_read(&mut bench);
    *bench.fake.clocks.locked() = Some(changed);
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.press(Key::Y);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = pause.locked();
    bench.screens();
    assert_eq!(bench.nav.system.clocks.sampled.unwrap().reading, reopened);
    drop(held);
    wait_reads(&mut bench, 5);
    assert_eq!(bench.nav.system.clocks.sampled.unwrap().reading, changed);
}

#[test]
fn clocks_backs_off_after_no_thread_and_recovers() {
    let reading = Reading::new(1_700_000_000_000, 1_700_000_005_000, Some(-5_000));
    let mut bench = open_clocks("clocks-backoff", reading);
    bench.fake.is_full.store(true, Ordering::Relaxed);
    assert_eq!(hardware_value(&mut bench), language::UNKNOWN);
    let first_retry = bench.nav.system.clocks.retry.expect("backoff set");
    std::thread::sleep(Duration::from_millis(5));
    for _ in 0..5 {
        bench.screens();
        assert_eq!(bench.nav.system.clocks.retry, Some(first_retry), "retried spawn during backoff");
    }
    bench.nav.system.clocks.retry = Instant::now().checked_sub(Duration::from_millis(1));
    bench.screens();
    assert!(bench.nav.system.clocks.retry.is_some_and(|at| at > first_retry));
    bench.fake.is_full.store(false, Ordering::Relaxed);
    bench.nav.system.clocks.retry = Instant::now().checked_sub(Duration::from_millis(1));
    wait_reads(&mut bench, 1);
    assert!(bench.nav.system.clocks.retry.is_none());
    assert_eq!(bench.nav.system.clocks.sampled.unwrap().reading, reading);
}
