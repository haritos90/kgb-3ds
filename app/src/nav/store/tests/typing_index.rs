//! Edge cases for scrolled typing and the held games index.

use server::games;
use server::platform::Fs;
use server::storage::{GAMES_FILE, GAMES_INDEX_FILE, PLAY_LATER_FILE};
use server::store::sources::identity::StoreId;
use ui::model::{StoreCheck, StoreSection};

use super::games::{ALL, select};
use super::typing::{found, gamed_on, put, spied};
use super::*;
use crate::nav::tests::answer;
use crate::tests::{SlowFs, card as folder};

#[test]
fn deleting_or_clearing_while_scrolled_down_never_shows_blank_rows() {
    // Backspace while scrolled past row 24.
    let mut bench = gamed_on(&SlowFs::new(folder("typing-scrolled-back")));
    bench.tap(Touch::Search);
    put(&mut bench, "game");
    list_over_keys(&mut bench);
    answer(&mut bench, Key::A);
    select(&mut bench, "Game 40");
    bench.nav.open_search();
    list_over_keys(&mut bench);
    let held = bench.fake.lane_pause.hold();
    put(&mut bench, "gam");
    let shown = list_over_keys(&mut bench);
    assert!(!shown.rows.rows.is_empty());
    assert!(shown.rows.rows.iter().all(|row| !row.name.is_empty()), "no blank rows: {:?}", shown.rows.rows);
    assert!(shown.counts.is_empty(), "counts stay hidden while waiting");
    drop(held);
    let settled = list_over_keys(&mut bench);
    assert!(settled.rows.rows[0].name.starts_with("Game"));
    assert_eq!(settled.rows.cursor, Some(0));
    assert!(!settled.counts.is_empty());
    answer(&mut bench, Key::A);

    // Backspace to empty while scrolled past row 24.
    bench.press(Key::B);
    list(&mut bench);
    select(&mut bench, "Game 40");
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    let held = bench.fake.lane_pause.hold();
    type_by_touch(&mut bench, "g");
    bench.screens();
    put(&mut bench, "");
    let shown = list_over_keys(&mut bench);
    assert!(!shown.rows.rows.is_empty());
    assert!(shown.rows.rows.iter().all(|row| !row.name.is_empty()), "no blank rows on empty: {:?}", shown.rows.rows);
    assert!(shown.counts.is_empty(), "counts stay hidden until top window loads");
    drop(held);
    let settled = list_over_keys(&mut bench);
    assert_eq!(settled.rows.rows[0].name, "Amber Hollow");
    assert_eq!(settled.rows.cursor, Some(0));
    assert_eq!(settled.counts[0], ALL);
    answer(&mut bench, Key::A);

    // Overlapping window still lands at row zero.
    select(&mut bench, "Game 15");
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    let held = bench.fake.lane_pause.hold();
    type_by_touch(&mut bench, "g");
    bench.screens();
    put(&mut bench, "");
    let shown = list_over_keys(&mut bench);
    assert!(shown.rows.rows.iter().all(|row| !row.name.is_empty()));
    assert!(shown.counts.is_empty());
    drop(held);
    let settled = list_over_keys(&mut bench);
    assert_eq!(settled.rows.rows[0].name, "Amber Hollow");
    assert_eq!(settled.rows.cursor, Some(0));
}

#[test]
fn a_busy_worker_pool_on_index_load_never_pauses_searches() {
    let (_, mut bench) = spied("typing-busy-load");
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.tap(Touch::Search);
    bench.screens();
    bench.fake.is_full.store(false, Ordering::Relaxed);
    type_by_touch(&mut bench, "bra");
    let shown = list_over_keys(&mut bench);
    assert_eq!(shown.search, "bra");
    assert_eq!(shown.counts, vec![1, 0, 1, 0]);
    assert_eq!(shown.rows.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Brass Lantern"]);
}

#[test]
fn opening_an_added_store_never_leaves_the_games_index_pinned() {
    let (_, mut bench) = spied("typing-open-added");
    let shelf = bench.app.state.shelf();
    let id = StoreId::of("https://store.example.org/a.unistore");

    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    assert!(shelf.index_bytes() > 0);
    bench.nav.store.open_added(id);
    assert_eq!(shelf.index_bytes(), 0, "open_added drops held index");

    bench.nav.store.enter(StoreSection::Games);
    assert_eq!(bench.nav.store.section, StoreSection::Games);
    bench.nav.store.games.open_search();
    list(&mut bench);
    assert!(shelf.index_bytes() > 0);
    bench.nav.store.enter(StoreSection::Homebrew);
    assert_eq!(shelf.index_bytes(), 0, "leaving Store drops held index");
}

#[test]
fn an_unreadable_play_later_does_not_reload_the_games_index() {
    let (spy, mut bench) = spied("typing-later-error");
    let shelf = bench.app.state.shelf();
    let index_bytes = spy.stat(GAMES_INDEX_FILE).unwrap().size as usize;
    // Play later sits last, so left wraps to it.
    bench.press(Key::Left);
    assert_eq!(list(&mut bench).filter, StoreFilter::PlayLater);

    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    assert_eq!(shelf.index_bytes(), index_bytes);

    spy.reset();
    bench.app.sd.write_all(PLAY_LATER_FILE, &vec![b' '; 70 << 10]).unwrap();
    type_by_touch(&mut bench, "a");
    for _ in 0..4 {
        bench.screens();
        bench.fake.workers.settle_lanes(&bench.fake.lane_pause);
    }
    assert!(bench.nav.store.games.has_failed());
    assert_eq!(shelf.index_bytes(), index_bytes, "games index stays held");
    assert_eq!(spy.index_io(), (0, 0), "play later error never reloads games index");
}

#[test]
fn a_card_search_overtaken_by_a_letter_stops_before_finishing() {
    let card = SlowFs::new(folder("typing-card-overtaken"));
    let mut bench = gamed_on(&card);
    bench.nav.store.games.index.limit = Some(0);
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    assert_eq!(bench.app.state.shelf().index_bytes(), 0);
    let opens = card.open_gate.calls();
    type_by_touch(&mut bench, "e");
    list_over_keys(&mut bench);
    let whole = card.open_gate.calls() - opens;
    assert!(whole >= 3, "card search opens index and table: {whole}");

    card.open_gate.close();
    type_by_touch(&mut bench, "m");
    bench.screens();
    type_by_touch(&mut bench, "b");
    bench.screens();
    let (opens, turn) = (card.open_gate.calls(), play_later::turn());
    card.open_gate.release();
    assert_eq!(found(&mut bench), ("emb".into(), vec!["Ember Quartet".into()]));
    // Other tests' lists have the rows read again.
    let again = play_later::turn().wrapping_sub(turn) as usize * whole;
    let opens = card.open_gate.calls() - opens;
    assert!((whole..=whole + again).contains(&opens), "overtaken card search stopped: {opens}, not {whole}");
}

#[test]
fn opening_search_after_an_external_table_update_still_holds_the_index() {
    let (spy, mut bench) = spied("typing-external-update");
    let shelf = bench.app.state.shelf();
    let mut table = bench.app.sd.read_all(GAMES_FILE).unwrap();
    table.extend_from_slice(
        b"0004000001009900\tgame\t\t\t16100\tpuzzle\t\ten\tdownload\tQuartz Signal\tKestrel\tCTR-P-QZZE\n",
    );
    bench.app.sd.write_all(GAMES_FILE, &table).unwrap();
    games::build(bench.app.sd.as_ref()).unwrap();

    bench.tap(Touch::Search);
    let shown = list_over_keys(&mut bench);
    assert_eq!(shown.check, StoreCheck::Current);
    assert!(shelf.index_bytes() > 0, "index loaded across external update");

    spy.reset();
    type_by_touch(&mut bench, "quartz");
    assert_eq!(found(&mut bench), ("quartz".into(), vec!["Quartz Signal".into()]));
    assert_eq!(spy.index_io(), (0, 0), "typing scans updated index in memory");
}

#[test]
fn done_after_scrolled_empty_backspace_always_reloads_the_whole_list() {
    let mut bench = gamed_on(&SlowFs::new(folder("typing-done-scrolled")));
    select(&mut bench, "Game 15");
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    let held = bench.fake.lane_pause.hold();
    type_by_touch(&mut bench, "g");
    bench.screens();
    put(&mut bench, "");
    answer(&mut bench, Key::A);
    for _ in 0..12 {
        bench.press(Key::Down);
    }
    drop(held);
    let shown = list(&mut bench);
    assert_eq!(shown.rows.total, ALL, "full list reloaded, not stuck at 24");
    assert_eq!(shown.counts[0], ALL);
    assert_eq!(shown.rows.rows[0].name, "Amber Hollow");
    assert!(!panel(&mut bench).position.is_empty());
}

#[test]
fn reloading_an_unsettled_view_after_scrolled_backspace_starts_at_row_zero() {
    let mut bench = gamed_on(&SlowFs::new(folder("typing-done-top")));
    select(&mut bench, "Game 40");
    bench.tap(Touch::Search);
    list_over_keys(&mut bench);
    let held = bench.fake.lane_pause.hold();
    type_by_touch(&mut bench, "g");
    bench.screens();
    put(&mut bench, "");
    answer(&mut bench, Key::A);
    for _ in 0..14 {
        bench.press(Key::Down);
    }
    drop(held);
    bench.fake.workers.settle_lanes(&bench.fake.lane_pause);
    bench.screens();
    bench.fake.workers.settle_lanes(&bench.fake.lane_pause);
    let Top::Store(shown) = bench.screens().0.body else { panic!("expected Store list") };
    assert_eq!(shown.rows.cursor, Some(0));
    assert!(shown.rows.rows.iter().all(|row| !row.name.is_empty()), "no blank top rows: {:?}", shown.rows.rows);
    assert_eq!(shown.rows.rows[0].name, "Amber Hollow");
    assert_eq!(shown.rows.total, ALL);
}
