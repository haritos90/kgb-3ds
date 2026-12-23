//! An added store used from its adding to its removal.

use std::time::Instant;

use server::host::Site;
use server::platform::Media;
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::{guarded_bench, has_prompt, open_tab, tour, wait_until};
use crate::period::CONFIRM_GUARD;
use crate::tests::{Bench, Fake};

const SHELF: &str = "https://apps.example.com/shelf.unistore";

/// The store's file, with one app.
fn serve(fake: &Fake) {
    let own = r#""title":"Shelf","author":"Pat","file":"shelf.unistore","version":3,"revision":1"#;
    let step = r#"{"type":"downloadFile","file":"https://files.example.com/app.3dsx","output":"/3ds/Cedar.3dsx"}"#;
    let app = format!(r#"{{"info":{{"title":"Cedar","version":"1.0","console":"3DS"}},"Cedar.3dsx":[{step}]}}"#);
    let bytes = format!(r#"{{"storeInfo":{{{own}}},"storeContent":[{app}]}}"#).into_bytes();
    fake.host.sites.serve(SHELF, Site::Body { length: Some(bytes.len() as u64), bytes });
}

/// Taps the open menu's row `label`.
fn choose(bench: &mut Bench, label: &str) {
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not a menu") };
    let at = menu.rows.rows.iter().position(|row| row.name == label).expect(label);
    bench.tap(Touch::Row(menu.rows.first + at));
}

/// Waits for a question with a confirm, then says yes.
fn agree(bench: &mut Bench, what: &str) {
    let is_ready = |bench: &mut Bench| {
        tick(bench);
        bench.screens().1.prompt.is_some_and(|sheet| sheet.confirm.is_some())
    };
    wait_until(|| is_ready(bench), what);
    std::thread::sleep(CONFIRM_GUARD);
    bench.press(Key::Y);
}

fn tick(bench: &mut Bench) {
    bench.app.tick_homebrew(false, Instant::now());
    bench.nav.tick(&bench.app, true);
}

/// Whether an added store lists its one app.
fn is_listed(bench: &mut Bench) -> bool {
    tick(bench);
    matches!(bench.screens().0.body, Top::AddedStore(shown) if shown.list.rows.total == 1)
}

#[test]
fn an_added_store_never_blocks_the_main_thread() {
    let mut bench = guarded_bench("nonblocking-added", |sd, fake| {
        tour::stock_store(sd, fake);
        serve(fake);
    });
    bench.app.should_serve = false;
    bench.fake.guard.arm();
    bench.list_titles([0x0004_0000_0000_0100], Media::Sd);
    open_tab(&mut bench, Tab::Store);
    bench.press(Key::Y);
    bench.press(Key::A);
    choose(&mut bench, "Add a store");
    assert!(has_prompt(&mut bench));
    std::thread::sleep(CONFIRM_GUARD);
    bench.press(Key::Y);
    bench.nav.typed(&bench.app, Some(SHELF.into()));
    agree(&mut bench, "the question to add");
    wait_until(|| is_listed(&mut bench), "the added store's list");
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::B);
    for (label, what) in [("Install", "the install"), ("Remove this store", "the removal")] {
        bench.press(Key::X);
        choose(&mut bench, label);
        agree(&mut bench, what);
        wait_until(|| bench.app.store_runs().iter().all(|run| run.is_ended()), "the run's end");
    }
    wait_until(|| !is_listed(&mut bench), "Homebrew again");
    bench.fake.guard.disarm();
}
