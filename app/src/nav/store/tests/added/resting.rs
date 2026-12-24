//! An app's words wait until the cursor rests on it.

use std::sync::atomic::Ordering;
use std::time::Duration;

use server::lock::LockExt;
use ui::pace::Pace;

use super::*;
use crate::period::{CURSOR_REST, FRAME};

/// `count` apps, each with words of its own.
fn worded(count: usize) -> Vec<Sold> {
    let more = |at: usize| format!(r#""author":"Ivo Penn","description":"Words {at:03}.","console":"3DS""#).leak();
    (0..count).map(|at| Sold { name: format!("App {at:03}"), more: more(at), ..sold("Moth Radio") }).collect()
}

fn lanes(bench: &Bench) -> usize {
    bench.fake.lane_spawns.load(Ordering::Acquire)
}

/// The card's name and words, drawn at `now`.
fn card_at(bench: &mut Bench, now: Instant) -> (String, String) {
    let Bottom::AddedStore(panel) = bench.screens_at(now).1.body else { panic!("not an added store's card") };
    let Some(StoreItem::App(card)) = panel.panel.item else { panic!("no card") };
    (card.name, card.description)
}

/// When the loop draws next without a press.
fn until(bench: &Bench) -> Option<Instant> {
    let Pace::Still { until, .. } = bench.nav.pace(&bench.app, &bench.view) else { panic!("the Store is moving") };
    until
}

fn told(at: usize, words: &str) -> (String, String) {
    (format!("App {at:03}"), words.into())
}

#[test]
fn a_held_key_over_200_apps_reads_only_where_it_ends() {
    let mut bench = shop("added-held", &worded(201));
    let (before, mut now) = (lanes(&bench), Instant::now() + CURSOR_REST);
    for at in 1..=200 {
        bench.press(Key::Down);
        now += FRAME;
        assert_eq!(card_at(&mut bench, now), told(at, ""), "the card shows what the list knows");
    }
    assert_eq!((lanes(&bench) - before, until(&bench)), (0, Some(now + CURSOR_REST)));
    now += CURSOR_REST;
    bench.screens_at(now);
    assert_eq!(card_at(&mut bench, now), told(200, "Words 200."));
    for _ in 0..10 {
        now += CURSOR_REST;
        bench.screens_at(now);
    }
    assert_eq!((lanes(&bench) - before, until(&bench)), (1, None), "read once, then nothing wakes the loop");
}

#[test]
fn one_reading_runs_at_a_time_and_the_newest_wish_wins() {
    let mut bench = shop("added-newest", &worded(4));
    bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    let (before, mut now) = (lanes(&bench), Instant::now());
    for at in 1..4 {
        bench.press(Key::Down);
        bench.screens_at(now);
        now += CURSOR_REST;
        assert_eq!(card_at(&mut bench, now), told(at, ""));
        assert_eq!((lanes(&bench) - before, until(&bench)), (1, None), "the first one still runs");
    }
    drop(held);
    wait_until(
        || {
            let (name, words) = card_at(&mut bench, now);
            assert!(name == "App 003" && ["", "Words 003."].contains(&words.as_str()), "{name}: {words}");
            !words.is_empty()
        },
        "the last app's words",
    );
    assert_eq!(lanes(&bench) - before, 2, "those passed over meanwhile are not read");
}

#[test]
fn without_a_thread_it_tries_again_after_another_rest() {
    let mut bench = shop("added-no-thread", &worded(2));
    bench.press(Key::Down);
    let mut now = Instant::now();
    bench.screens_at(now);
    bench.fake.is_full.store(true, Ordering::Relaxed);
    now += CURSOR_REST;
    bench.screens_at(now);
    assert_eq!(until(&bench), None, "a passed time would draw without end");
    bench.fake.is_full.store(false, Ordering::Relaxed);
    bench.screens_at(now);
    assert_eq!(until(&bench), Some(now + CURSOR_REST));
    now += CURSOR_REST;
    bench.screens_at(now);
    assert_eq!(card_at(&mut bench, now), told(1, "Words 001."));
}

#[test]
fn details_asks_at_once_and_keeps_its_rows_in_place() {
    let mut bench = shop("added-details-words", &worded(1));
    bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    let before = lanes(&bench);
    option(&mut bench, "Details");
    let waiting = page(&mut bench);
    // Its words, and its notes with its screenshots.
    assert_eq!((lanes(&bench) - before, value(&waiting, "About")), (2, Some("…")));
    drop(held);
    wait_until(|| value(&page(&mut bench), "About") == Some("Words 000."), "the words");
    let labels = |facts: &[(String, String)]| facts.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    assert_eq!(labels(&page(&mut bench)), labels(&waiting));
}

#[test]
fn a_check_that_moves_the_apps_shows_no_words_of_another() {
    let mut apps = worded(2);
    let mut bench = shop("added-moved-words", &apps);
    let now = Instant::now() + CURSOR_REST;
    bench.screens_at(now);
    assert_eq!(card_at(&mut bench, now), told(0, "Words 000."));
    apps.remove(0);
    serve(&bench, LINK, shelf(SHELF, 2, &apps));
    option(&mut bench, "Check now");
    let mut seen = Vec::new();
    for _ in 0..6 {
        bench.app.tick_homebrew(false, Instant::now());
        bench.nav.tick(&bench.app, true);
        seen.push(card_at(&mut bench, now));
    }
    let own = [told(0, "Words 000."), told(1, ""), told(1, "Words 001.")];
    assert!(seen.iter().all(|card| own.contains(card)), "{seen:?}");
    bench.screens_at(now + Duration::from_secs(1));
    assert_eq!(card_at(&mut bench, now + Duration::from_secs(1)), told(1, "Words 001."));
}
