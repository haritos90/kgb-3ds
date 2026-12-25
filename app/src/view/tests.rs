//! When the status row reads the battery and free space.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::period::WATCHER_SILENCE;
use server::platform::Space;
use server::state::{Ask, Watch};

use super::*;
use crate::tests::{Bench, answered};

/// A page asks once, as page `watcher`.
fn watch(state: &Arc<State>, watcher: u32) {
    let ask = Ask { watcher, since: 0, until: Instant::now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Nothing));
}

/// NAND free bytes after a sample reading `free`.
fn sampled(bench: &mut Bench, free: u64, is_lit: bool) -> Option<u64> {
    *bench.fake.nand_space.locked() = Some(Space { free, total: 100 });
    bench.view.status.sample_shown(&bench.app, is_lit);
    bench.view.status.nand.map(|space| space.free)
}

#[test]
fn battery_and_space_are_read_while_lit_or_watched() {
    let mut bench = Bench::new("view-shown", Some(&answered()));
    let state = bench.app.state.clone();
    assert_eq!(sampled(&mut bench, 90, true), Some(90), "lit and unwatched");
    assert_eq!(sampled(&mut bench, 80, false), Some(90), "dark and unwatched");
    watch(&state, 1);
    assert_eq!(sampled(&mut bench, 70, false), Some(70), "dark and watched");
    state.leave(1);
    let start = Instant::now();
    for second in 0..WATCHER_SILENCE.as_secs() {
        state.tidy_pictures(start + Duration::from_secs(second));
        assert_eq!(sampled(&mut bench, 60, false), Some(70), "the page left");
    }
}

#[test]
fn a_silent_page_is_read_for_until_it_is_dropped() {
    let mut bench = Bench::new("view-silent", Some(&answered()));
    let state = bench.app.state.clone();
    watch(&state, 1);
    let start = Instant::now();
    state.tidy_pictures(start + WATCHER_SILENCE / 2);
    assert_eq!(sampled(&mut bench, 50, false), Some(50), "still kept");
    state.tidy_pictures(start + WATCHER_SILENCE);
    assert_eq!(sampled(&mut bench, 40, false), Some(50), "dropped");
}

#[test]
fn take_space_never_clobbers_battery_from_apply_battery() {
    let mut bench = Bench::new("view-battery-keep", Some(&answered()));
    bench.fake.battery.store(10, Ordering::Relaxed);
    bench.view.status.apply_battery(&bench.app.state, Battery { level: Some(85), is_charging: true });
    *bench.fake.nand_space.locked() = Some(Space { free: 40, total: 80 });
    bench.view.status.sample_shown(&bench.app, true);
    assert_eq!(bench.view.status.nand, Some(Space { free: 40, total: 80 }));
    assert_eq!(bench.view.status.battery, Some(85));
    assert!(bench.view.status.is_charging);
}

fn wait_until(done: impl Fn() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn slow_space_reads_never_block_sample_shown_and_coalesce_overlapping_polls() {
    use server::card::dirs;
    use server::time::Formats;

    use crate::nav;
    use crate::tests::{Fake, SlowFs, card};
    use crate::whole::FsExt;

    let raw = card("view-slow-space");
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let sd_first = Space { free: 100, total: 200 };
    let nand_first = Space { free: 50, total: 80 };
    slow.set_space(sd_first);
    let fake = Fake::new();
    *fake.nand_space.locked() = Some(nand_first);
    let mut bench = Bench::on_fake(slow.clone(), fake);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    slow.space_gate.close();
    bench.fake.nand_gate.close();

    let before_stamp = bench.view.status.stamp();
    bench.view.status.sample_shown(&bench.app, true);
    wait_until(|| slow.space_gate.calls() == 1, "background space read never started");
    // Extra polls while blocked must not spawn overlapping workers.
    for _ in 0..3 {
        bench.view.status.sample_shown(&bench.app, true);
    }
    assert_eq!(slow.space_gate.calls(), 1);
    assert_eq!(bench.view.status.sd, None);
    assert_eq!(bench.view.status.nand, None);
    // Unblock SD first; worker still waits on slow NAND read.
    slow.space_gate.release();
    wait_until(|| bench.fake.nand_gate.calls() == 1, "nand space read never started");
    bench.view.status.sample_shown(&bench.app, true);
    assert_eq!(slow.space_gate.calls(), 1);
    assert_eq!(bench.view.status.sd, None);
    bench.app.signals.take_finished();
    bench.fake.nand_gate.release();

    wait_until(|| bench.view.status.space.has_result(), "space read never finished");
    wait_until(|| bench.app.signals.take_finished(), "space lane never signaled finished");
    bench.view.status.take_space(&bench.app.state);
    assert_eq!(bench.view.status.sd, Some(sd_first));
    assert_eq!(bench.view.status.nand, Some(nand_first));
    assert_ne!(bench.view.status.stamp(), before_stamp);

    // A refresh keeps displaying last known values while in flight.
    let sd_next = Space { free: 90, total: 200 };
    let nand_next = Space { free: 45, total: 80 };
    slow.set_space(sd_next);
    *bench.fake.nand_space.locked() = Some(nand_next);
    slow.space_gate.close();
    let mid_stamp = bench.view.status.stamp();
    bench.view.status.sample_shown(&bench.app, true);
    wait_until(|| slow.space_gate.calls() == 2, "refresh space read never started");
    assert_eq!(bench.view.status.sd, Some(sd_first));
    assert_eq!(bench.view.status.nand, Some(nand_first));
    assert_eq!(bench.view.status.stamp(), mid_stamp);
    slow.space_gate.release();
    wait_until(|| bench.view.status.space.has_result(), "refresh space read never finished");
    bench.view.status.follow(&bench.app);
    assert_eq!(bench.view.status.sd, Some(sd_next));
    assert_eq!(bench.view.status.nand, Some(nand_next));
    assert_ne!(bench.view.status.stamp(), mid_stamp);
}
