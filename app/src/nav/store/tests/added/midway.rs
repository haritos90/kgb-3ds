//! Added stores' screens as something ends or fails midway.

use std::sync::atomic::{AtomicBool, Ordering};

use server::host::Site;
use server::lock::LockExt;
use server::state::Which;
use server::store::follow::Phase;

use super::*;
use crate::period::CURSOR_REST;
use crate::remote::Source;
use crate::tests::SlowFs;

/// What a sheet says over a failing card.
const FAILED: [&str; 2] = ["Operation failed", "Try again"];

/// Leaves the section, past the others, and opens it again.
fn reopen(bench: &mut Bench) {
    for _ in 0..3 {
        bench.press(Key::Select);
        settle(bench);
    }
}

#[test]
fn a_failing_card_is_told_on_the_list_details_and_the_sheets() {
    let card = SlowFs::new(crate::tests::card("added-card"));
    let mut bench = shop_on(card.clone(), &[sold("Moth Radio"), sold("Glass Tides")]);
    let [file, index] = kept(&bench);
    *card.broken.locked() = Some(file);
    go_to(&mut bench, "Moth Radio");
    added(&mut bench);
    bench.screens_at(Instant::now() + CURSOR_REST);
    settle(&mut bench);
    let facts = details(&mut bench);
    assert_eq!((value(&facts, "Latest"), value(&facts, "About")), (Some("1.0.0"), None));
    bench.press(Key::B);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!((lines(&sheet), sheet.confirm.is_some()), (FAILED.into(), true));
    answer(&mut bench, Key::B);
    // The list itself comes from the index.
    *card.broken.locked() = Some(index);
    reopen(&mut bench);
    let shown = added(&mut bench).list;
    assert_eq!((shown.check, shown.has_table, shown.rows.total), (StoreCheck::Unread, false, 0));
    let store = added_panel(&mut bench).store;
    assert_eq!([store.cause.as_str(), store.advice.as_str()], FAILED);
    *card.broken.locked() = None;
    reopen(&mut bench);
    assert_eq!((added(&mut bench).list.check, rows(&mut bench).len()), (StoreCheck::Current, 2));
}

/// Serves half of `bytes`, as a network lost midway does.
fn cut(bench: &Bench, link: &str, bytes: &[u8]) {
    let length = Some(bytes.len() as u64);
    bench.fake.host.sites.serve(link, Site::Body { bytes: bytes[..bytes.len() / 2].to_vec(), length });
}

#[test]
fn a_network_lost_midway_keeps_what_was_there() {
    let mut bench = shop("added-cut", &[sold("Moth Radio")]);
    cut(&bench, LINK, shelf(SHELF, 2, &[sold("Moth Radio"), sold("Glass Tides")]).as_bytes());
    option(&mut bench, "Check now");
    settle(&mut bench);
    assert_eq!((added(&mut bench).list.check, rows(&mut bench).len()), (StoreCheck::Failed, 1));
    cut(&bench, &format!("{FILES}/moth-radio.3dsx"), b"Moth Radio");
    run(&mut bench, "Install");
    finish(&mut bench);
    assert!(matches!(bench.app.store_runs()[0].look().phase, Phase::Ended(Err(_))));
    assert_eq!((on_card(&bench, &place_of("Moth Radio")), stands(&mut bench)[0].1), (None, Standing::Absent));
    // A store whose first file never came stays, with why.
    let other = "https://mirror.example.com/pier.unistore";
    let pier = shelf("Pier", 1, &[sold("Glass Tides")]);
    cut(&bench, other, pier.as_bytes());
    add(&mut bench, other);
    let shown = added(&mut bench);
    assert_eq!((shown.store.as_str(), shown.list.check), ("pier.unistore", StoreCheck::Failed));
    assert!(!added_panel(&mut bench).store.cause.is_empty());
    serve(&bench, other, pier);
    option(&mut bench, "Check now");
    settle(&mut bench);
    assert_eq!((added(&mut bench).store.as_str(), rows(&mut bench).len()), ("Pier", 1));
}

#[test]
fn a_first_add_cancelled_in_activity_closes_what_its_section_shows() {
    for what in ["list", "options", "remove"] {
        let mut bench = stocked(&format!("added-first-{what}"));
        bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
        let go = Arc::<AtomicBool>::default();
        let bytes = shelf(SHELF, 1, &[sold("Moth Radio")]).into_bytes();
        bench.fake.host.sites.serve(LINK, Site::Paused { bytes, at: 1, go: go.clone() });
        add(&mut bench, LINK);
        assert_eq!(added(&mut bench).store, "shelf.unistore");
        match what {
            "options" => drop(bench.press(Key::A)),
            "remove" => drop(option(&mut bench, "Remove this store")),
            _ => {}
        }
        assert_eq!(asked(&mut bench).is_some(), what == "remove");
        bench.app.cancel(Which::Every, Source::Console);
        go.store(true, Ordering::Relaxed);
        wait_until(|| bench.app.stores.list().is_empty(), "the end of the fetch");
        settle(&mut bench);
        assert_eq!(asked(&mut bench), None, "{what}");
        let (top, bottom) = bench.screens();
        assert!(matches!((top.body, bottom.body), (Top::Store(_), Bottom::StorePanel(_))), "{what}");
    }
}
