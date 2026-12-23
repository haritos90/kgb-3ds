//! Play later changes made faster than the card writes.

use std::sync::atomic::Ordering;

use server::games::play_later;
use server::storage::PLAY_LATER_FILE;

use super::games::{BRASS, DUSK, first_option, gamed, games_of, place, select};
use super::*;
use crate::tests::{Fake, SlowFs, card as folder};

const PATIENCE: Duration = Duration::from_secs(5);

fn listed(bench: &Bench) -> Vec<u64> {
    play_later::entries(bench.app.sd.as_ref()).unwrap().into_iter().map(|entry| entry.id).collect()
}

fn standing(bench: &mut Bench, name: &str) -> Standing {
    let rows = names(bench);
    rows.into_iter().find(|(own, _)| own == name).expect(name).1
}

/// Draws frames until `done`.
fn until(bench: &mut Bench, done: impl Fn(&mut Bench) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done(bench) {
        assert!(Instant::now() < deadline, "it never came");
        std::thread::yield_now();
        settle(bench);
    }
}

#[test]
fn marks_made_during_a_write_show_at_once_and_are_written_in_order() {
    let mut bench = gamed("marks-order");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    for name in ["Amber Hollow", "Brass Lantern"] {
        select(&mut bench, name);
        option(&mut bench, "Add to Play later");
        assert_eq!(standing(&mut bench, name), Standing::Listed, "{name}");
        assert_eq!(first_option(&mut bench).0, "Remove from Play later");
    }
    select(&mut bench, "Amber Hollow");
    option(&mut bench, "Remove from Play later");
    assert_eq!(standing(&mut bench, "Amber Hollow"), Standing::Absent);
    assert!(listed(&bench).is_empty() && bench.toast().is_none());
    drop(held);
    // Only the last of the three writes leaves Brass alone.
    until(&mut bench, |bench| listed(bench) == [BRASS]);
    until(&mut bench, |bench| list(bench).counts[3] == 1);
    assert_eq!(standing(&mut bench, "Amber Hollow"), Standing::Absent);
    assert_eq!(standing(&mut bench, "Brass Lantern"), Standing::Listed);
}

#[test]
fn a_mark_that_fails_goes_back_and_says_why() {
    let card = SlowFs::new(folder("marks-failed"));
    let bench = Bench::on_card(card.clone(), &unchecked(), Fake::new());
    place(&bench);
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    let mut bench = games_of(opened(bench));
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    select(&mut bench, "Brass Lantern");
    option(&mut bench, "Add to Play later");
    assert_eq!(standing(&mut bench, "Brass Lantern"), Standing::Listed);
    *card.broken.lock().unwrap() = Some(PLAY_LATER_FILE);
    drop(held);
    until(&mut bench, |bench| standing(bench, "Brass Lantern") == Standing::Absent);
    assert!(bench.toast().is_some_and(|text| text.starts_with("Not changed: ")));
    assert_eq!(first_option(&mut bench).0, "Add to Play later");
}

#[test]
fn marks_go_on_after_the_tab_is_left() {
    let mut bench = gamed("marks-left");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    for name in ["Amber Hollow", "Brass Lantern"] {
        select(&mut bench, name);
        option(&mut bench, "Add to Play later");
    }
    bench.tap(Touch::Tab(Tab::Home));
    drop(held);
    until(&mut bench, |bench| listed(bench).len() == 2);
}

#[test]
fn a_mark_without_a_thread_waits_and_is_written_by_the_close() {
    let mut bench = gamed("marks-no-thread");
    bench.fake.is_full.store(true, Ordering::Relaxed);
    select(&mut bench, "Brass Lantern");
    option(&mut bench, "Add to Play later");
    assert_eq!(standing(&mut bench, "Brass Lantern"), Standing::Listed);
    assert!(listed(&bench).is_empty() && bench.toast().is_none());
    bench.nav.keep_marks(&bench.app);
    assert_eq!(listed(&bench), [BRASS]);
}

#[test]
fn closing_writes_what_waits_behind_a_running_write() {
    let mut bench = gamed("marks-closing");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    for name in ["Amber Hollow", "Brass Lantern"] {
        select(&mut bench, name);
        option(&mut bench, "Add to Play later");
    }
    bench.nav.keep_marks(&bench.app);
    assert_eq!(listed(&bench), [BRASS], "the first write still runs");
    drop(held);
    until(&mut bench, |bench| listed(bench).len() == 2);
}
