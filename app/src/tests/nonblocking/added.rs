//! An added store used from its adding to its removal.

use std::time::Instant;

use server::host::Site;
use server::platform::Media;
use ui::model::{Bottom, Key, Menu, Tab, Top, Touch};

use super::{guarded_bench, has_prompt, open_tab, tour, wait_until};
use crate::period::CONFIRM_GUARD;
use crate::tests::{Bench, Fake, code_picture};

const SHELF: &str = "https://apps.example.com/shelf.unistore";
const APPS: [&str; 2] = ["Cedar", "Maple"];

/// The store's file, with both apps at `version`.
fn serve(fake: &Fake, version: u32) {
    let own = format!(r#""title":"Shelf","author":"Pat","file":"shelf.unistore","version":3,"revision":{version}"#);
    let app = |name: &&str| {
        let link = format!("https://files.example.com/{name}.3dsx");
        fake.host.sites.serve(&link, Site::Body { bytes: name.as_bytes().to_vec(), length: None });
        let step = format!(r#"{{"type":"downloadFile","file":"{link}","output":"/3ds/{name}.3dsx"}}"#);
        format!(r#"{{"info":{{"title":"{name}","version":"{version}.0","console":"3DS"}},"{name}.3dsx":[{step}]}}"#)
    };
    let apps = APPS.each_ref().map(app).join(",");
    let bytes = format!(r#"{{"storeInfo":{{{own}}},"storeContent":[{apps}]}}"#).into_bytes();
    fake.host.sites.serve(SHELF, Site::Body { length: Some(bytes.len() as u64), bytes });
}

/// Taps the open menu's row `label`, scrolling to it.
fn choose(bench: &mut Bench, label: &str) {
    let mut menu = open_menu(bench);
    for _ in 0..menu.rows.total {
        if let Some(at) = menu.rows.rows.iter().position(|row| row.name == label) {
            bench.tap(Touch::Row(at));
            return;
        }
        bench.press(Key::Down);
        menu = open_menu(bench);
    }
    panic!("no row {label}");
}

fn open_menu(bench: &mut Bench) -> Menu {
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not a menu") };
    menu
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

/// Chooses Options' row `label` and says yes to its sheet.
fn order(bench: &mut Bench, label: &str) {
    bench.press(Key::A);
    choose(bench, label);
    agree(bench, label);
}

fn tick(bench: &mut Bench) {
    bench.app.tick_homebrew(false, Instant::now());
    bench.nav.tick(&bench.app, true);
}

/// How many of the added store's apps a filter counts.
fn counted(bench: &mut Bench, filter: usize) -> Option<usize> {
    tick(bench);
    let Top::AddedStore(shown) = bench.screens().0.body else { return None };
    shown.list.counts.get(filter).copied()
}

/// Opens Add a store's chooser from View.
fn open_chooser(bench: &mut Bench) {
    bench.press(Key::Y);
    bench.press(Key::A);
    choose(bench, "Add a store");
    assert!(has_prompt(bench));
    std::thread::sleep(CONFIRM_GUARD);
}

#[test]
fn an_added_store_never_blocks_the_main_thread() {
    const INSTALLED: usize = 1;
    const UPDATES: usize = 2;
    let mut bench = guarded_bench("nonblocking-added", |sd, fake| {
        tour::stock_store(sd, fake);
        serve(fake, 1);
    });
    bench.app.should_serve = false;
    bench.fake.guard.arm();
    bench.list_titles([0x0004_0000_0000_0100], Media::Sd);
    open_tab(&mut bench, Tab::Store);
    // A scanned code first, then the same link typed.
    for is_scanned in [true, false] {
        open_chooser(&mut bench);
        if is_scanned {
            bench.press(Key::A);
            // A picture shown before the camera opens is lost.
            wait_until(|| bench.fake.lens.is_open(), "the camera");
            bench.fake.lens.show(code_picture(SHELF));
        } else {
            bench.press(Key::Y);
            bench.nav.typed(&bench.app, Some(SHELF.into()));
        }
        agree(&mut bench, "the question to add");
        wait_until(|| counted(&mut bench, 0) == Some(APPS.len()), "the added store's list");
        if is_scanned {
            order(&mut bench, "Remove this store");
            wait_until(|| counted(&mut bench, 0).is_none(), "Homebrew again");
        }
    }
    bench.press(Key::A);
    choose(&mut bench, "Details");
    bench.screens();
    bench.press(Key::B);
    bench.press(Key::B);
    for at in 1..=APPS.len() {
        order(&mut bench, "Install");
        wait_until(|| counted(&mut bench, INSTALLED) == Some(at), "the install");
        bench.press(Key::Down);
    }
    serve(&bench.fake, 2);
    bench.press(Key::A);
    choose(&mut bench, "Check now");
    wait_until(|| counted(&mut bench, UPDATES) == Some(APPS.len()), "the updates");
    order(&mut bench, "Update all");
    wait_until(|| counted(&mut bench, UPDATES) == Some(0), "their end");
    order(&mut bench, "Remove");
    wait_until(|| counted(&mut bench, INSTALLED) == Some(1), "the app's removal");
    order(&mut bench, "Remove this store");
    wait_until(|| counted(&mut bench, 0).is_none(), "Homebrew again");
    bench.fake.guard.disarm();
}
