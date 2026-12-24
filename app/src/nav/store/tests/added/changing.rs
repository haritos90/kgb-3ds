//! A store's file replaced under what was read from it.

use std::sync::atomic::Ordering;

use server::lock::LockExt;
use server::state::Reach;
use ui::model::Prompt;

use super::*;
use crate::tests::SlowFs;

/// Fetches the store's next file while no screen follows.
fn land(bench: &Bench, revision: i64, apps: &[Sold]) {
    serve(bench, LINK, shelf(SHELF, revision, apps));
    bench.app.stores.refresh(bench.app.stores.list()[0].id, Reach::Anywhere).unwrap();
    bench.app.stores.work();
}

/// Opens `label`'s sheet; `apps` land before it reads the store.
fn overtaken(bench: &mut Bench, label: &str, apps: &[Sold]) -> Prompt {
    bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    option(bench, label);
    assert!(prompt(bench).confirm.is_none(), "it still reads");
    land(bench, 9, apps);
    drop(held);
    let sheet = offered(bench);
    settle(bench);
    sheet
}

/// The open sheet once its reading ended.
fn offered(bench: &mut Bench) -> Prompt {
    wait_until(|| asked(bench).is_none_or(|sheet| sheet.confirm.is_some()), "the sheet's reading");
    prompt(bench)
}

/// Fetches the next file, and lets the screens follow.
fn renewed(bench: &mut Bench, revision: i64, apps: &[Sold]) {
    land(bench, revision, apps);
    settle(bench);
}

#[test]
fn pages_of_an_app_that_a_check_takes_out_close() {
    for what in ["options", "details", "category"] {
        let mut bench = shop(&format!("added-taken-{what}"), &[sold("Moth Radio"), sold("Glass Tides")]);
        go_to(&mut bench, "Moth Radio");
        match what {
            "options" => drop(bench.press(Key::A)),
            "details" => drop(option(&mut bench, "Details")),
            _ => choose_view(&mut bench, "Category"),
        }
        let plain = r#""author":"Ivo Penn","console":"3DS""#;
        renewed(&mut bench, 10, &[Sold { more: plain, ..sold("Glass Tides") }]);
        let bottom = bench.screens().1.body;
        let is_right = match what {
            // Its one value left keeps every app.
            "category" => matches!(&bottom, Bottom::Menu(menu) if menu.rows.total == 1),
            _ => matches!(bottom, Bottom::AddedStore(_)),
        };
        assert!(is_right, "{what}");
        assert_eq!(bench.nav.store.apps().find("Moth Radio").map(|app| app.place), None);
    }
}

#[test]
fn a_yes_installs_what_the_sheet_said_whatever_the_file_says_now() {
    let mut bench = shop("added-late-yes", &[sold("Moth Radio")]);
    option(&mut bench, "Install");
    assert_eq!(offered(&mut bench).name, "Moth Radio 1.0.0");
    let other =
        Sold { version: "1.1.0", scripts: fetching("other", "other.3dsx", "/3ds/other.3dsx"), ..sold("Moth Radio") };
    serve(&bench, &format!("{FILES}/other.3dsx"), "other");
    renewed(&mut bench, 10, &[sold("Glass Tides"), other]);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, &place_of("Moth Radio")).as_deref(), Some(&b"Moth Radio"[..]));
    assert_eq!(on_card(&bench, "/3ds/other.3dsx"), None);
    let both = [("Glass Tides".into(), Standing::Absent), ("Moth Radio".into(), Standing::Update)];
    assert_eq!(stands(&mut bench), both);
}

const CHANGED: [&str; 2] = ["File changed since it was read", "Refresh the list"];

#[test]
fn an_install_tried_again_takes_the_app_as_listed_now() {
    let mut bench = shop("added-again", &[sold("Moth Radio")]);
    let newer = Sold { version: "1.1.0", ..sold("Moth Radio") };
    let sheet = overtaken(&mut bench, "Install", &[sold("Glass Tides"), newer]);
    assert_eq!((lines(&sheet), sheet.name.as_str()), (CHANGED.into(), "Moth Radio 1.0.0"));
    answer(&mut bench, Key::Y);
    let sheet = offered(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Install?", "Moth Radio 1.1.0"));
    assert_eq!(sheet.confirm.map(|own| own.label).as_deref(), Some("Install"));
    answer(&mut bench, Key::Y);
    wait_until(|| !bench.app.store_runs().is_empty(), "the run");
    finish(&mut bench);
    assert!(on_card(&bench, &place_of("Moth Radio")).is_some());
}

#[test]
fn an_app_no_longer_listed_closes_the_sheet_with_a_word() {
    let mut bench = shop("added-again-gone", &[sold("Moth Radio")]);
    overtaken(&mut bench, "Install", &[sold("Glass Tides"), sold("Night Ferry")]);
    answer(&mut bench, Key::Y);
    wait_until(|| asked(&mut bench).is_none(), "the sheet's end");
    assert_eq!(bench.toast().as_deref(), Some("Not started: not found"));
}

/// Moth Radio's old row, as `card` cannot read the newer.
fn outdated(test: &str) -> (Bench, Arc<SlowFs>) {
    let card = SlowFs::new(crate::tests::card(test));
    let mut bench = shop_on(card.clone(), &[sold("Moth Radio")]);
    let [_, index] = kept(&bench);
    land(&bench, 10, &[Sold { version: "1.1.0", ..sold("Moth Radio") }]);
    *card.broken.locked() = Some(index);
    settle(&mut bench);
    (bench, card)
}

#[test]
fn rows_kept_over_a_failed_reading_say_so_until_the_next() {
    let (mut bench, card) = outdated("added-kept");
    let shown = added(&mut bench).list;
    assert_eq!((shown.check, shown.has_table, shown.rows.total), (StoreCheck::Unread, true, 1));
    assert_eq!(bench.nav.store.apps().find("Moth Radio").unwrap().release.version, "1.0.0");
    // The next move of the list reads the file.
    *card.broken.locked() = None;
    relist(&bench, &[app(ANVIL, "2.3.0")]);
    settle(&mut bench);
    assert_eq!(added(&mut bench).list.check, StoreCheck::Current);
    assert_eq!(bench.nav.store.apps().find("Moth Radio").unwrap().release.version, "1.1.0");
}

#[test]
fn a_list_that_was_not_read_is_read_again_with_the_sheet() {
    let (mut bench, card) = outdated("added-again-card");
    option(&mut bench, "Install");
    let sheet = offered(&mut bench);
    assert_eq!((lines(&sheet), sheet.name.as_str()), (CHANGED.into(), "Moth Radio 1.0.0"));
    *card.broken.locked() = None;
    answer(&mut bench, Key::Y);
    let sheet = offered(&mut bench);
    let button = sheet.confirm.map(|own| own.label);
    assert_eq!((sheet.name.as_str(), button.as_deref()), ("Moth Radio 1.1.0", Some("Install")));
}

#[test]
fn update_all_tried_again_keeps_the_updates_still_listed() {
    let apps = [sold("Moth Radio"), sold("Glass Tides"), sold("Night Ferry")];
    let mut bench = shop("added-again-every", &apps);
    for app in &apps {
        go_to(&mut bench, &app.name);
        run(&mut bench, "Install");
        finish(&mut bench);
    }
    let at =
        |version, names: &[&str]| -> Vec<Sold> { names.iter().map(|name| Sold { version, ..sold(name) }).collect() };
    land(&bench, 2, &at("1.1.0", &["Moth Radio", "Glass Tides", "Night Ferry"]));
    settle(&mut bench);
    let sheet = overtaken(&mut bench, "Update all", &at("1.2.0", &["Moth Radio", "Night Ferry"]));
    assert_eq!((lines(&sheet), sheet.title.as_str()), (CHANGED.into(), "Update 3 apps?"));
    answer(&mut bench, Key::Y);
    let sheet = offered(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Update 2 apps?", "Moth Radio, Night Ferry"));
    assert_eq!(sheet.confirm.map(|own| own.label).as_deref(), Some("Update"));
}
