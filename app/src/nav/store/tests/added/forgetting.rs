//! Taking an added store off, whatever else goes on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::host::Site;
use server::storage::STORES_FILE;
use server::store::follow::Phase;

use super::*;
use crate::nav::confirm::Ask;
use crate::nav::tests::pass_guard;

/// Opens Remove this store and confirms it.
fn forget(bench: &mut Bench) {
    option(bench, "Remove this store");
    assert_eq!(prompt(bench).title, "Remove this store?");
    answer(bench, Key::Y);
    settle(bench);
}

/// A site that sends one byte, then waits.
fn paused(bench: &Bench, link: &str, bytes: &[u8]) -> Arc<AtomicBool> {
    let go = Arc::<AtomicBool>::default();
    bench.fake.host.sites.serve(link, Site::Paused { bytes: bytes.to_vec(), at: 1, go: go.clone() });
    go
}

fn is_homebrew(bench: &mut Bench) -> bool {
    bench.screens();
    matches!(bench.screens().0.body, Top::Store(list) if list.section == ui::model::StoreSection::Homebrew)
}

#[test]
fn it_asks_says_what_stays_and_leaves_the_apps_on_the_card() {
    let mut bench = shop("added-forget", &[sold("Moth Radio"), sold("Glass Tides")]);
    go_to(&mut bench, "Moth Radio");
    run(&mut bench, "Install");
    finish(&mut bench);
    option(&mut bench, "Remove this store");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Remove this store?", SHELF));
    assert_eq!(lines(&sheet), ["Its list and update checks go", "1 installed app stays"]);
    let buttons = (sheet.cancel.label.as_str(), sheet.confirm.as_ref().map(|own| own.label.as_str()));
    assert_eq!((buttons, sheet.is_dangerous), (("Keep", Some("Remove")), true));
    let facts = page(&mut bench);
    assert_eq!(value(&facts, "Address"), Some("apps.example.com/shelf.unistore"));
    assert_eq!(value(&facts, "Moth Radio"), Some("1.0.0"));
    answer(&mut bench, Key::B);
    assert_eq!(added(&mut bench).store, SHELF, "Keep keeps it");
    forget(&mut bench);
    assert!(is_homebrew(&mut bench));
    assert!(bench.app.stores.list().is_empty());
    assert!(on_card(&bench, &place_of("Moth Radio")).is_some());
    let written = String::from_utf8(bench.app.sd.read_all(STORES_FILE).unwrap()).unwrap();
    assert!(!written.contains("example"), "{written}");
    let page = sections(&mut bench);
    assert_eq!(page.rows.total, 3, "Homebrew, Games and Add a store");
    bench.press(Key::B);
    bench.press(Key::B);
    // The same link brings the apps back under it.
    add(&mut bench, LINK);
    assert_eq!(stands(&mut bench)[1], ("Moth Radio".into(), Standing::Installed));
    go_to(&mut bench, "Moth Radio");
    bench.press(Key::A);
    assert_eq!(pairs(&menu(&mut bench))[2], ("Remove", ""));
}

#[test]
fn while_it_is_fetched_the_fetch_ends_and_nothing_joins() {
    let mut bench = stocked("added-forget-fetched");
    bench.fake.all_workers_apart.store(true, Ordering::Relaxed);
    let go = paused(&bench, LINK, shelf(SHELF, 1, &[sold("Moth Radio")]).as_bytes());
    type_link(&mut bench, LINK);
    prompt(&mut bench);
    answer(&mut bench, Key::Y);
    settle(&mut bench);
    let shown = added(&mut bench);
    assert_eq!((shown.store.as_str(), shown.list.check), ("shelf.unistore", StoreCheck::Checking));
    bench.press(Key::A);
    let offered = pairs(&menu(&mut bench)).iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>();
    assert_eq!(offered, ["Search", "Clear search", "Check now", "Remove this store"]);
    assert!(!menu(&mut bench).rows.rows[2].is_enabled, "it is being checked");
    bench.press(Key::B);
    forget(&mut bench);
    wait_until(|| bench.app.stores.list().is_empty(), "the removal");
    go.store(true, Ordering::Relaxed);
    wait_until(|| bench.app.state.transfer_count() == 0, "the fetch's end");
    settle(&mut bench);
    assert!(is_homebrew(&mut bench) && bench.app.stores.list().is_empty());
}

#[test]
fn a_waiting_install_is_cancelled_and_a_running_one_ends_by_itself() {
    let mut bench = shop("added-forget-waiting", &[sold("Moth Radio"), sold("Glass Tides")]);
    let go = paused(&bench, &format!("{FILES}/moth-radio.3dsx"), b"Moth Radio");
    go_to(&mut bench, "Moth Radio");
    run(&mut bench, "Install");
    wait_until(|| bench.app.store_runs().iter().any(|run| run.look().step > 0), "the first step");
    go_to(&mut bench, "Glass Tides");
    run(&mut bench, "Install");
    wait_until(|| bench.app.store_runs().len() == 2, "the second run");
    option(&mut bench, "Remove this store");
    let sheet = prompt(&mut bench);
    assert_eq!(lines(&sheet)[1], "1 waiting install is cancelled");
    let facts = page(&mut bench);
    assert_eq!(value(&facts, "Queued"), Some("Glass Tides"));
    assert_eq!(value(&facts, "Moth Radio"), Some("Installing"), "it goes on");
    answer(&mut bench, Key::Y);
    settle(&mut bench);
    wait_until(|| bench.app.stores.list().is_empty(), "the removal");
    assert!(is_homebrew(&mut bench));
    go.store(true, Ordering::Relaxed);
    finish(&mut bench);
    let ends: Vec<_> =
        bench.app.store_runs().iter().map(|run| (run.app.clone(), run.look().phase == Phase::Ended(Ok(())))).collect();
    assert_eq!(ends, [("Moth Radio".into(), true), ("Glass Tides".into(), false)]);
    assert!(on_card(&bench, &place_of("Moth Radio")).is_some());
    assert_eq!(on_card(&bench, &place_of("Glass Tides")), None);
}

#[test]
fn an_install_that_stopped_midway_is_no_installed_app() {
    let step = |file: &str| {
        format!(r#"{{"type":"downloadFile","file":"{FILES}/{file}.3dsx","output":"/3ds/moth/{file}.3dsx"}}"#)
    };
    let scripts = format!(r#""Both":[{},{}]"#, step("glass-tides"), step("moth-radio"));
    let mut bench = shop("added-forget-partial", &[Sold { scripts, ..sold("Moth Radio") }, sold("Glass Tides")]);
    go_to(&mut bench, "Glass Tides");
    run(&mut bench, "Install");
    finish(&mut bench);
    let go = paused(&bench, &format!("{FILES}/moth-radio.3dsx"), b"Moth Radio");
    go_to(&mut bench, "Moth Radio");
    run(&mut bench, "Install");
    let running = |bench: &Bench| bench.app.store_runs().into_iter().find(|run| run.app == "Moth Radio");
    wait_until(|| running(&bench).is_some_and(|run| run.look().step > 1), "the second step");
    option(&mut bench, "Remove this store");
    assert_eq!(lines(&prompt(&mut bench))[1..], ["1 installed app stays"]);
    // It ends under the open sheet, which follows.
    running(&bench).unwrap().cancel();
    go.store(true, Ordering::Relaxed);
    finish(&mut bench);
    assert!(on_card(&bench, "/3ds/moth/glass-tides.3dsx").is_some());
    let facts = page(&mut bench);
    assert_eq!((value(&facts, "Moth Radio"), value(&facts, "Glass Tides")), (None, Some("1.0.0")));
    assert_eq!(lines(&prompt(&mut bench))[1..], ["1 installed app stays"]);
}

/// Takes the open store off from elsewhere.
fn vanish(bench: &mut Bench) {
    let id = bench.app.stores.list()[0].id;
    let store = bench.app.store_opener().open().unwrap();
    bench.app.stores.remove(id, &store).unwrap();
    settle(bench);
}

#[test]
fn a_store_gone_under_its_pages_and_sheets_leads_back_to_homebrew() {
    for (at, name) in ["list", "options", "details", "view", "section", "install", "every", "forget"].iter().enumerate()
    {
        let apps = [sold("Moth Radio"), sold("Glass Tides")];
        let mut bench = shop(&format!("added-gone-{name}"), &apps);
        if *name == "every" {
            for app in &apps {
                go_to(&mut bench, &app.name);
                run(&mut bench, "Install");
                finish(&mut bench);
            }
            serve(&bench, LINK, shelf(SHELF, 2, &apps.each_ref().map(|app| Sold { version: "2.0.0", ..app.clone() })));
            option(&mut bench, "Check now");
            settle(&mut bench);
        }
        match at {
            0 => {}
            1 => drop(bench.press(Key::A)),
            2 => drop(option(&mut bench, "Details")),
            3 => drop(bench.press(Key::Y)),
            4 => drop(sections(&mut bench)),
            5 => drop(option(&mut bench, "Install")),
            6 => drop(option(&mut bench, "Update all")),
            _ => drop(option(&mut bench, "Remove this store")),
        }
        assert_eq!(asked(&mut bench).is_some(), at > 4, "{name}");
        vanish(&mut bench);
        assert_eq!(asked(&mut bench), None, "{name}");
        assert!(is_homebrew(&mut bench), "{name}");
        assert!(matches!(bench.screens().1.body, Bottom::StorePanel(_)), "{name}");
        assert_eq!(names(&mut bench).len(), 1, "{name}");
    }
}

#[test]
fn an_order_given_as_the_store_goes_places_nothing() {
    let mut bench = shop("added-late", &[sold("Moth Radio")]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    let Some(Ask::Store(sheet)) = bench.nav.ask.take() else { panic!("no sheet") };
    vanish(&mut bench);
    bench.nav.ask = Some(Ask::Store(sheet));
    answer(&mut bench, Key::Y);
    settle(&mut bench);
    finish(&mut bench);
    assert!(bench.app.store_runs().is_empty());
    assert!(bench.toast().is_some_and(|toast| toast.starts_with("Not started")));
    assert_eq!(on_card(&bench, &place_of("Moth Radio")), None);
}

#[test]
fn a_page_may_not_take_a_store_off() {
    let mut bench = shop("added-forget-page", &[sold("Moth Radio")]);
    option(&mut bench, "Remove this store");
    prompt(&mut bench);
    pass_guard(&mut bench);
    let bit = crate::buttons::Buttons::from(Key::Y);
    let none = crate::buttons::Buttons::empty();
    bench.keys(&crate::nav::Keys::new(bit, bit, bit, (none, 0), None).by(crate::remote::Source::Page));
    settle(&mut bench);
    assert!(asked(&mut bench).is_some());
    assert_eq!(bench.app.stores.list().len(), 1);
}
