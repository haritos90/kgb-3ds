//! What the shelf keeps, drops and counts.

use std::time::Duration;

use super::*;
use crate::config::Settings;
use crate::games::tests::{fixture, indexed, on_card, place};
use crate::homebrew::tests::app;
use crate::homebrew::{Release, Releases};
use crate::host::HostFs;
use crate::period::NEWS_KEPT;
use crate::storage::GAMES_FILE;

/// The catalogue a shelf finds on `fs`.
fn ready(shelf: &Shelf, fs: &HostFs) -> Catalogue {
    match shelf.games(fs).unwrap() {
        Found::Ready(catalogue) => catalogue,
        other => panic!("{other:?}"),
    }
}

/// The shelf's own moves; every test moves the list's turn.
fn moves(shelf: &Shelf) -> u32 {
    shelf.moves.load(Ordering::Acquire)
}

fn searching(text: &str) -> Query {
    Query { text: text.into(), ..Query::default() }
}

#[test]
fn a_pages_query_is_kept_for_a_minute_after_its_last_window() {
    let (fs, _, _) = indexed("shelf-slot", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let catalogue = ready(&shelf, &fs);
    let marks = Arc::new(catalogue.marks(&fs, &TitleIds::default(), &TitleIds::default()).unwrap());
    let start = Instant::now();
    let asked = |text: &str, marks: &Arc<RowMarks>, seconds| {
        shelf.matches(&fs, &catalogue, searching(text), marks, start + Duration::from_secs(seconds)).unwrap()
    };
    let first = asked("zorbel", &marks, 0);
    assert_eq!(shelf.query_bytes(), Some(first.bytes()));
    assert!(Arc::ptr_eq(&first, &asked("zorbel", &marks, 40)), "the next window");
    shelf.sweep(start + Duration::from_secs(99));
    assert!(Arc::ptr_eq(&first, &asked("zorbel", &marks, 99)), "each window renews it");
    shelf.sweep(start + Duration::from_secs(159));
    assert_eq!(shelf.query_bytes(), None, "a silent minute drops it");
    let again = asked("zorbel", &marks, 160);
    assert!(again == first && !Arc::ptr_eq(&first, &again));
    assert!(!Arc::ptr_eq(&again, &asked("zorbel", &marks, 220)), "found too old, unswept");
    let other = asked("quintaro", &marks, 221);
    assert_eq!(shelf.query_bytes(), Some(other.bytes()), "one query at a time");
    let newer = Arc::new((*marks).clone());
    assert!(!Arc::ptr_eq(&other, &asked("quintaro", &newer, 222)), "other marks, another answer");
    shelf.drop_query();
    assert_eq!(shelf.query_bytes(), None);
}

#[test]
fn a_new_table_or_index_drops_what_was_kept_and_moves_the_turn() {
    let (fs, root, _) = indexed("shelf-table", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let old = ready(&shelf, &fs);
    let marks = shelf.marks(&fs, &old, &TitleIds::default()).unwrap();
    shelf.matches(&fs, &old, Query::default(), &marks, Instant::now()).unwrap();
    assert_eq!((ready(&shelf, &fs), moves(&shelf)), (old, 0), "the first look is no change");
    place(&root, (fixture::table() + &fixture::line(400)).as_bytes());
    assert_eq!((shelf.games(&fs).unwrap(), moves(&shelf)), (Found::Unindexed, 1));
    assert_eq!(shelf.query_bytes(), None);
    let newer = games::build(&fs).unwrap();
    assert_eq!((ready(&shelf, &fs), moves(&shelf)), (newer, 2));
    std::fs::remove_file(on_card(&root, GAMES_FILE)).unwrap();
    assert_eq!((shelf.games(&fs).unwrap(), moves(&shelf)), (Found::NoTable, 3));
    assert_eq!((shelf.games(&fs).unwrap(), moves(&shelf)), (Found::NoTable, 3));
    shelf.forget_games();
    assert_eq!(moves(&shelf), 4, "told of a new table");
}

#[test]
fn a_changed_share_moves_the_turn_and_the_same_does_not() {
    let shelf = Shelf::default();
    let shares = [
        Share { region: Some("EUR"), ..Share::default() },
        Share { games: CheckState::Checking, ..Share::default() },
        Share { homebrew: CheckState::Failed, ..Share::default() },
        Share { apps: Some(Arc::default()), ..Share::default() },
    ];
    for (at, share) in (1..).zip(shares) {
        shelf.publish(share.clone());
        shelf.publish(share.clone());
        assert_eq!((shelf.share(), moves(&shelf)), (share, at));
    }
}

#[test]
fn a_reading_of_the_same_apps_moves_nothing() {
    let relay = Release { added: Some(0), ..app("Relay", "v1", "2026-05-01") };
    let releases = Arc::new(Releases { releases: vec![relay], skipped: 0 });
    let of = |releases: &Arc<Releases>, now: u64| Share {
        apps: Some(Arc::new(Apps::new(releases, now, Vec::new()))),
        ..Share::default()
    };
    let shelf = Shelf::default();
    shelf.publish(of(&releases, 1));
    shelf.publish(of(&releases, 2));
    assert_eq!(moves(&shelf), 1);
    let later = NEWS_KEPT.as_secs();
    shelf.publish(of(&releases, later));
    assert_eq!(moves(&shelf), 2, "another standing");
    shelf.publish(of(&Arc::new((*releases).clone()), later));
    assert_eq!(moves(&shelf), 3, "another table");
}

#[test]
fn marks_are_made_again_for_other_titles_and_a_changed_list() {
    let (fs, _, _) = indexed("shelf-marks", fixture::table().as_bytes());
    let shelf = Shelf::default();
    let catalogue = ready(&shelf, &fs);
    let marked = |installed: &TitleIds| shelf.marks(&fs, &catalogue, installed).unwrap();
    let none = TitleIds::default();
    // Other tests change lists of their own meanwhile.
    let is_reused = loop {
        let turn = play_later::turn();
        let pair = [marked(&none), marked(&none)];
        if play_later::turn() == turn {
            break Arc::ptr_eq(&pair[0], &pair[1]);
        }
    };
    assert!(is_reused);
    let before = marked(&none);
    assert_ne!(marked(&TitleIds::new([fixture::id(4)])), before);
    let turn = shelf.turn();
    assert!(play_later::add(&fs, fixture::id(5), "Later", 1, &none).unwrap());
    assert_ne!(shelf.turn(), turn);
    assert_ne!(marked(&none), before);
    let turn = shelf.turn();
    assert!(play_later::remove(&fs, fixture::id(5)).unwrap());
    assert_ne!(shelf.turn(), turn);
    assert_eq!(marked(&none), before);
}

#[test]
fn the_state_holds_one_shelf() {
    let state = State::new(Settings::default());
    state.shelf().publish(Share { games: CheckState::Checking, ..Share::default() });
    assert_eq!(state.shelf().share().games, CheckState::Checking);
}

#[test]
fn a_held_index_loads_and_goes_when_released_or_stale() {
    let (fs, root, catalogue) = indexed("shelf-index", fixture::table().as_bytes());
    let index_bytes = std::fs::metadata(on_card(&root, crate::storage::GAMES_INDEX_FILE)).unwrap().len() as usize;
    let shelf = Arc::new(Shelf::default());
    assert_eq!(shelf.index_bytes(), 0);

    let hold = shelf.hold_index();
    let stale_turn = hold.turn();
    assert!(shelf.load_index(&fs, stale_turn).unwrap());
    assert_eq!(shelf.index_bytes(), index_bytes);
    assert!(shelf.loaded(&catalogue).is_some());

    drop(hold);
    assert_eq!(shelf.index_bytes(), 0, "freed at once on release");
    assert!(shelf.loaded(&catalogue).is_none());
    assert!(!shelf.load_index(&fs, stale_turn).unwrap(), "stale turn lands nothing");
    assert_eq!(shelf.index_bytes(), 0);

    let hold = shelf.hold_index();
    assert!(shelf.load_index(&fs, hold.turn()).unwrap());
    shelf.forget_games();
    assert_eq!(shelf.index_bytes(), 0, "dropped on forget");
    assert!(!shelf.load_index(&fs, hold.turn()).unwrap(), "old turn after forget");
    drop(hold);

    let hold = shelf.hold_index();
    assert!(shelf.load_index(&fs, hold.turn()).unwrap());
    place(&root, (fixture::table() + &fixture::line(400)).as_bytes());
    assert_eq!(shelf.games(&fs).unwrap(), Found::Unindexed);
    assert_eq!(shelf.index_bytes(), 0, "dropped once table changed");
}

#[test]
fn window_on_rejects_a_changed_table_while_loaded_is_held() {
    let (fs, root, _) = indexed("shelf-window-stale", fixture::table().as_bytes());
    let shelf = Arc::new(Shelf::default());
    let hold = shelf.hold_index();
    assert!(shelf.load_index(&fs, hold.turn()).unwrap());
    let rows = crate::store::games::browse_from(
        &shelf,
        &fs,
        &crate::store::games::View::default(),
        &TitleIds::default(),
        None,
    )
    .unwrap();
    place(&root, (fixture::table() + &fixture::line(400)).as_bytes());
    let error = rows.window_on(&shelf, &fs, 0, 5).unwrap_err();
    assert_eq!(crate::failure::Failure::carried(&error), Some(crate::failure::Failure::FileChanged));
    drop(hold);
}
