//! Added stores through the app, on made-up sites.

mod adding;
mod by_hand;
mod changing;
mod forgetting;
mod holding;
mod installing;
mod midway;
mod resting;
mod showing;
mod starting;
mod telling;
mod viewing;

use std::sync::Arc;

use server::card::dirs::STORES;
use server::platform::Fs;
use ui::Canvas;
use ui::model::{AddedList, AddedPanel, AddedStore, Opens, StoreCheck, StoreRow};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top};

use super::placing::{asked, finish, lines, on_card, page, placed_over, prompt, run};
use super::*;
use crate::nav::tests::answer;
use crate::tests::wait_until;

pub(super) const LINK: &str = "https://apps.example.com/shelf.unistore";
pub(super) const SHELF: &str = "Harbor Shelf";
const FILES: &str = "https://files.example.com";

/// One app of a made-up store's file.
#[derive(Clone)]
struct Sold {
    name: String,
    version: &'static str,
    /// More of its facts, as the file writes them.
    more: &'static str,
    scripts: String,
}

/// A script that downloads `from` to `to`.
fn fetching(name: &str, from: &str, to: &str) -> String {
    format!(r#""{name}":[{{"type":"downloadFile","file":"{FILES}/{from}","output":"{to}"}}]"#)
}

/// An app of one `.3dsx`, which its file names.
fn sold(name: &str) -> Sold {
    let file = format!("{}.3dsx", name.to_lowercase().replace(' ', "-"));
    let more = r#""author":"Ivo Penn","category":["utility","save-tool"],"description":"Made up.","console":"3DS""#;
    Sold { name: name.into(), version: "1.0.0", more, scripts: fetching(&file, &file, &format!("%3DSX%/{file}")) }
}

/// Where `sold` puts the app `name`.
fn place_of(name: &str) -> String {
    format!("/3ds/{}.3dsx", name.to_lowercase().replace(' ', "-"))
}

/// A store's file under `title`.
fn shelf(title: &str, revision: i64, apps: &[Sold]) -> String {
    let app = |Sold { name, version, more, scripts }: &Sold| {
        let facts =
            format!(r#""title":"{name}","version":"{version}","last_updated":"2026-11-22 at 10:00 (UTC)",{more}"#);
        let scripts = if scripts.is_empty() { String::new() } else { format!(",{scripts}") };
        format!(r#"{{"info":{{{facts}}}{scripts}}}"#)
    };
    let apps: Vec<String> = apps.iter().map(app).collect();
    let own =
        format!(r#""title":"{title}","author":"Mira Alder","file":"x.unistore","version":3,"revision":{revision}"#);
    format!(r#"{{"storeInfo":{{{own}}},"storeContent":[{}]}}"#, apps.join(","))
}

fn serve(bench: &Bench, link: &str, bytes: impl Into<Vec<u8>>) {
    let bytes = bytes.into();
    let length = Some(bytes.len() as u64);
    bench.fake.host.sites.serve(link, server::host::Site::Body { bytes, length });
}

/// Opens the Section page on its last row.
fn sections(bench: &mut Bench) -> Menu {
    choose_view(bench, "Section");
    menu(bench)
}

/// Chooses Add a store on the Section page.
fn choose_add(bench: &mut Bench) {
    sections(bench);
    while at_cursor(bench) != "Add a store" {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
}

/// Types `link` into the keyboard the chooser opens.
fn type_link(bench: &mut Bench, link: &str) {
    choose_add(bench);
    let Flow::Type(input) = answer(bench, Key::Y) else { panic!("no keyboard") };
    assert_eq!((input.hint, input.initial.as_str()), ("Link", "https://"));
    bench.nav.typed(&bench.app, Some(link.into()));
}

/// Adds the store at `link`, and lets its list come.
fn add(bench: &mut Bench, link: &str) {
    type_link(bench, link);
    assert_eq!(prompt(bench).title, "Add this store?");
    answer(bench, Key::Y);
    settle(bench);
}

fn added(bench: &mut Bench) -> AddedList {
    bench.screens();
    bench.screens();
    let Top::AddedStore(list) = bench.screens().0.body else { panic!("not an added store's list") };
    list
}

fn added_panel(bench: &mut Bench) -> AddedPanel {
    added(bench);
    let Bottom::AddedStore(panel) = bench.screens().1.body else { panic!("not an added store's card") };
    *panel
}

fn rows(bench: &mut Bench) -> Vec<StoreRow> {
    added(bench).list.rows.rows
}

/// Each row's name and standing in the open added store.
fn stands(bench: &mut Bench) -> Vec<(String, Standing)> {
    rows(bench).into_iter().map(|row| (row.name, row.standing)).collect()
}

/// Moves the cursor to the added store's app `name`.
fn go_to(bench: &mut Bench, name: &str) {
    let to = rows(bench).iter().position(|row| row.name == name).expect(name);
    let at = added(bench).list.rows.cursor.expect("a cursor");
    for _ in 0..at.abs_diff(to) {
        bench.press(if at < to { Key::Down } else { Key::Up });
    }
}

/// The Store with Homebrew's Lantern, and `apps` in `SHELF`.
fn shop(test: &str, apps: &[Sold]) -> Bench {
    shop_on(crate::tests::card(test), apps)
}

/// The same on a `card` that can fail or wait.
fn shop_on(card: Arc<dyn Fs>, apps: &[Sold]) -> Bench {
    let bodies: [(&str, &[u8]); 1] = [("lantern.3dsx", b"homebrew's")];
    let mut bench = placed_over(card, &[placing::lantern("")], &bodies, &unchecked());
    // The cursor rests only where a test says so.
    bench.hold_clock();
    for app in apps {
        let file = place_of(&app.name);
        serve(&bench, &format!("{FILES}/{}", server::paths::name(&file)), app.name.as_bytes());
    }
    serve(&bench, LINK, shelf(SHELF, 1, apps));
    add(&mut bench, LINK);
    bench
}

/// The first store's file and index.
fn kept(bench: &Bench) -> [&'static str; 2] {
    let id = bench.app.stores.list()[0].id;
    ["unistore", "index"].map(|end| &*Box::leak(format!("{STORES}/{id}.{end}").into_boxed_str()))
}

/// Draws both screens as they stand.
fn drawn(bench: &mut Bench) {
    bench.screens();
    let (top, bottom) = bench.screens();
    draw_top(&mut Canvas::new(TOP.0, TOP.1), &top);
    draw_bottom(&mut Canvas::new(BOTTOM.0, BOTTOM.1), &bottom);
}
