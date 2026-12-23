//! Lists and marks that the card does not give.

use std::sync::atomic::Ordering;

use server::storage::{GAMES_FILE, PLAY_LATER_FILE};
use ui::model::StoreCheck;

use super::games::{ALL, DUSK, first_option, games_of, place};
use super::*;
use crate::tests::{Fake, SlowFs, card as folder};

/// Log lines that name `file`.
fn told(bench: &Bench, file: &str) -> usize {
    let locale = crate::language::locale();
    bench.app.state.with_log_since(0, |fresh| fresh.lines.filter(|line| line.text(locale).contains(file)).count())
}

/// How the list came, and its rows in all.
fn state(bench: &mut Bench) -> (StoreCheck, usize) {
    let shown = list(bench);
    (shown.check, shown.rows.total)
}

/// The Games section over `card`, its table indexed.
fn gamed_on(card: std::sync::Arc<SlowFs>) -> Bench {
    let bench = Bench::on_card(card, &unchecked(), Fake::new());
    place(&bench);
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    games_of(opened(bench))
}

#[test]
fn a_games_table_that_cannot_be_read_says_so_in_each_view() {
    let card = SlowFs::new(folder("unread-games"));
    let mut bench = gamed_on(card.clone());
    assert_eq!(state(&mut bench), (StoreCheck::Current, ALL));
    *card.broken.lock().unwrap() = Some(GAMES_FILE);
    for filter in [StoreFilter::Installed, StoreFilter::NotInstalled, StoreFilter::All] {
        show(&mut bench, filter);
        assert_eq!(state(&mut bench), (StoreCheck::Unread, 0), "{filter:?}");
        assert!(panel(&mut bench).item.is_none() && list(&mut bench).counts.is_empty());
    }
    assert_eq!(told(&bench, GAMES_FILE), 1);
    let started = bench.fake.lane_spawns.load(Ordering::Relaxed);
    settle(&mut bench);
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Relaxed), started, "it waits before the next try");
    assert!(bench.nav.store.until().is_some(), "which the frames come back for");
    show(&mut bench, StoreFilter::PlayLater);
    assert_ne!(list(&mut bench).check, StoreCheck::Unread, "its own file reads");
    *card.broken.lock().unwrap() = None;
    show(&mut bench, StoreFilter::All);
    assert_eq!(state(&mut bench), (StoreCheck::Current, ALL));
}

#[test]
fn an_unreadable_play_later_leaves_the_games_without_its_marks() {
    let card = folder("unread-later");
    card.mkdirs(server::card::dirs::APP).unwrap();
    // Longer than any list the app writes.
    card.write_all(PLAY_LATER_FILE, &vec![b' '; 70 << 10]).unwrap();
    let mut bench = gamed_on(SlowFs::new(card));
    for _ in 0..2 {
        assert_eq!(state(&mut bench), (StoreCheck::Current, ALL));
        assert_eq!(list(&mut bench).counts, [ALL, 1, ALL - 1], "Play later is not counted");
        show(&mut bench, StoreFilter::PlayLater);
        assert_eq!(state(&mut bench), (StoreCheck::Unread, 0));
        show(&mut bench, StoreFilter::All);
    }
    assert_eq!((told(&bench, PLAY_LATER_FILE), told(&bench, GAMES_FILE)), (1, 0));
    option(&mut bench, "Add to Play later");
    list(&mut bench);
    assert!(bench.toast().is_some_and(|text| text.starts_with("Not changed: ")));
    bench.app.sd.remove_file(PLAY_LATER_FILE).unwrap();
    show(&mut bench, StoreFilter::PlayLater);
    assert_eq!(state(&mut bench), (StoreCheck::Current, 0));
    show(&mut bench, StoreFilter::All);
    assert_eq!(list(&mut bench).counts[3], 0);
    assert_eq!(first_option(&mut bench).0, "Add to Play later");
}

#[test]
fn a_homebrew_table_that_cannot_be_read_says_so() {
    let bench = Bench::new("unread-homebrew", Some(&unchecked()));
    stock(&bench, &ROWS);
    bench.app.sd.write_all(RELEASES_FILE, b"no table\n").unwrap();
    let mut bench = opened(bench);
    assert_eq!(state(&mut bench), (StoreCheck::Unread, 0));
    bench.nav.titles.reload();
    settle(&mut bench);
    assert_eq!((state(&mut bench), told(&bench, RELEASES_FILE)), ((StoreCheck::Unread, 0), 1));
}
