//! Added stores as KGB starts, and as it closes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use server::host::Site;
use server::period::UPDATE_CHECK_SETTLE;
use server::platform::Fs;
use server::storage::STORES_FILE;

use super::placing::question;
use super::*;
use crate::tests::{Fake, OWN, Served, SlowFs};

/// KGB started again on `sd`, whose site serves `apps`.
fn again(sd: Arc<dyn Fs>, settings: &Settings, revision: i64, apps: &[Sold]) -> Bench {
    let bench = Bench::on_card(sd, settings, Fake::installed(OWN, Served::new()));
    serve(&bench, LINK, shelf(SHELF, revision, apps));
    bench.read_titles(&[]);
    opened(bench)
}

/// Long enough after the start for the checks, with Wi-Fi.
fn wait_for_checks(bench: &mut Bench) {
    for _ in 0..4 {
        bench.app.tick_homebrew(true, Instant::now() + UPDATE_CHECK_SETTLE + Duration::from_secs(1));
        bench.nav.tick(&bench.app, true);
        bench.screens();
    }
}

/// Opens the first added store.
fn open_first(bench: &mut Bench) {
    bench.press(Key::Select);
    bench.press(Key::Select);
    settle(bench);
}

fn closed(bench: &mut Bench) -> Arc<dyn Fs> {
    bench.app.shut_down();
    wait_until(|| !bench.app.is_settling(), "closing");
    bench.app.sd.clone()
}

#[test]
fn the_start_checks_them_with_the_homebrew_list_and_not_without() {
    for is_on in [true, false] {
        let mut first = shop(&format!("added-start-{is_on}"), &[sold("Moth Radio")]);
        let sd = closed(&mut first);
        drop(first);
        let settings = Settings { has_list_check: is_on, ..unchecked() };
        let mut bench = again(sd, &settings, 2, &[sold("Moth Radio"), sold("Glass Tides")]);
        open_first(&mut bench);
        assert_eq!(rows(&mut bench).len(), 1, "the kept list shows before any check");
        wait_for_checks(&mut bench);
        assert_eq!(rows(&mut bench).len(), if is_on { 2 } else { 1 });
        option(&mut bench, "Check now");
        settle(&mut bench);
        assert_eq!(rows(&mut bench).len(), 2, "Check now asks whatever the switch says");
    }
}

#[test]
fn an_update_found_at_the_start_shows_when_the_section_opens() {
    let radio = sold("Moth Radio");
    let mut first = shop("added-start-update", std::slice::from_ref(&radio));
    run(&mut first, "Install");
    finish(&mut first);
    let sd = closed(&mut first);
    drop(first);
    let settings = Settings { has_list_check: true, ..unchecked() };
    let mut bench = again(sd, &settings, 2, &[Sold { version: "1.2.0", ..radio }]);
    wait_for_checks(&mut bench);
    open_first(&mut bench);
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Update)]);
}

#[test]
fn check_for_updates_asks_for_every_added_store() {
    let mut bench = shop("added-check-all", &[sold("Moth Radio")]);
    let other = "https://mirror.example.com/pier.unistore";
    serve(&bench, other, shelf("Pier", 1, &[sold("Glass Tides")]));
    add(&mut bench, other);
    serve(&bench, LINK, shelf(SHELF, 2, &[sold("Moth Radio")]));
    serve(&bench, other, shelf("Pier", 3, &[sold("Glass Tides")]));
    bench.app.check_updates();
    settle(&mut bench);
    let revisions: Vec<i64> = bench.app.stores.list().iter().map(|source| source.revision).collect();
    assert_eq!(revisions, [2, 3]);
}

#[test]
fn a_fetch_that_waits_or_runs_keeps_the_network() {
    let mut bench = shop("added-network", &[sold("Moth Radio")]);
    let id = bench.app.stores.list()[0].id;
    let wants = |bench: &Bench| bench.app.wants_network(Instant::now());
    assert!(!wants(&bench));
    bench.app.stores.refresh(id, server::state::Reach::Anywhere).unwrap();
    assert!(wants(&bench), "it waits");
    let go = Arc::<AtomicBool>::default();
    let bytes = shelf(SHELF, 2, &[]).into_bytes();
    bench.fake.host.sites.serve(LINK, Site::Paused { bytes, at: 1, go: go.clone() });
    bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
    bench.app.work_stores();
    wait_until(|| !bench.app.stores.is_waiting(), "the fetch's start");
    assert!(wants(&bench), "it runs");
    go.store(true, Ordering::Relaxed);
    wait_until(|| !bench.app.stores.is_fetching(id), "the fetch's end");
    settle(&mut bench);
    assert!(!wants(&bench));
}

#[test]
fn closing_during_a_removal_leaves_the_store_whole_or_gone() {
    for is_written in [false, true] {
        let test = format!("added-close-removal-{is_written}");
        let card = SlowFs::new(crate::tests::card(&test));
        let mut bench = shop_on(card.clone(), &[sold("Moth Radio")]);
        bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
        let files = kept(&bench);
        option(&mut bench, "Remove this store");
        // Held at the list's writing, or at the files' deletion.
        let gate = if is_written { &card.remove_gate } else { &card.write_gate };
        gate.close();
        let before = gate.calls();
        answer(&mut bench, Key::Y);
        wait_until(|| gate.calls() > before, "the removal's start");
        let sd = closed(&mut bench);
        // The card as it is when KGB is gone.
        let left = crate::tests::card(&format!("{test}-left"));
        left.mkdirs(STORES).unwrap();
        for path in [STORES_FILE, files[0], files[1]] {
            sd.read_all(path).into_iter().for_each(|bytes| left.write_all(path, &bytes).unwrap());
        }
        gate.release();
        wait_until(|| bench.app.stores.list().is_empty(), "the removal's end");
        let mut next = again(left, &unchecked(), 1, &[]);
        assert_eq!(next.app.stores.list().len(), usize::from(!is_written));
        if !is_written {
            open_first(&mut next);
            assert_eq!(stands(&mut next), [("Moth Radio".into(), Standing::Absent)]);
        }
    }
}

#[test]
fn closing_ends_a_fetch_and_an_install_and_keeps_the_store() {
    for what in ["fetch", "install", "sheet"] {
        let mut bench = shop(&format!("added-close-{what}"), &[sold("Moth Radio")]);
        let go = Arc::<AtomicBool>::default();
        let paused = |bytes: &[u8]| Site::Paused { bytes: bytes.to_vec(), at: 1, go: go.clone() };
        bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
        match what {
            "fetch" => {
                bench.fake.host.sites.serve(LINK, paused(shelf(SHELF, 2, &[]).as_bytes()));
                option(&mut bench, "Check now");
                settle(&mut bench);
                wait_until(|| bench.app.stores.is_fetching(bench.app.stores.list()[0].id), "the fetch");
            }
            "install" => {
                bench.fake.host.sites.serve(&format!("{FILES}/moth-radio.3dsx"), paused(b"Moth Radio"));
                option(&mut bench, "Install");
                question(&mut bench);
                wait_until(
                    || {
                        bench.screens();
                        asked(&mut bench).is_some_and(|sheet| sheet.confirm.is_some())
                    },
                    "the sheet",
                );
                answer(&mut bench, Key::Y);
                wait_until(|| bench.app.store_runs().iter().any(|run| run.look().step > 0), "the first step");
            }
            _ => drop(option(&mut bench, "Install")),
        }
        let sd = closed(&mut bench);
        go.store(true, Ordering::Relaxed);
        drop(bench);
        let mut bench = again(sd, &unchecked(), 1, &[]);
        open_first(&mut bench);
        assert_eq!(added(&mut bench).store, SHELF, "{what}");
        assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Absent)], "{what}");
    }
}
