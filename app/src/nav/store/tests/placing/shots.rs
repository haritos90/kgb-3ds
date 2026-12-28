//! Change notes and screenshots, read from a made-up site.

use server::lock::LockExt;
use ui::Canvas;
use ui::model::{Menu, PictureControls, PictureSwitch};
use ui::screens::{BOTTOM, TOP};

use super::*;
use crate::tests::glass::file_of;

/// An app with notes and `shots` of the made-up site.
fn shown(shots: &[&str]) -> Made {
    let line = |name: &&str| ["shot\t", WEB, "/", name, "\tThe ", name, "\n"].concat();
    let shots: String = shots.iter().map(line).collect();
    let notes = format!("notes\t## New\\n- **Faster** lists\\n- Fix by @sample in {WEB}/pull/7\n");
    lantern(&format!("wiki\t{WEB}/wiki\n{notes}{shots}"))
}

/// A picture of both screens.
fn both() -> Vec<u8> {
    let (mut top, mut bottom) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
    top.clear(0x3070C0);
    bottom.clear(0x40A040);
    file_of(&top, &bottom)
}

fn alone() -> Vec<u8> {
    file_of(&Canvas::new(TOP.0, TOP.1), &Canvas::new(TOP.0, 0))
}

/// The lines of running text among Details' `rows`.
fn told(rows: Vec<FactRow>) -> Vec<String> {
    let line = |row| if let FactRow::Line(text) = row { Some(text) } else { None };
    rows.into_iter().filter_map(line).collect()
}

/// The links asked for since the bench started.
fn asked(bench: &Bench) -> Vec<String> {
    bench.fake.asked.locked().clone()
}

fn read(bench: &mut Bench) {
    (0..4).for_each(|_| drop(bench.screens()));
}

fn controls(bench: &mut Bench) -> PictureControls {
    read(bench);
    let Bottom::Picture(controls) = bench.screens().1.body else { panic!("not the controls") };
    controls
}

/// Options' row about screenshots, and whether it opens.
fn row(bench: &mut Bench) -> (String, bool) {
    read(bench);
    let Bottom::Menu(Menu { rows, .. }) = bench.screens().1.body else { panic!("not Options") };
    let row = rows.rows.into_iter().find(|row| row.name == "Screenshots").expect("the row");
    (row.value, row.is_enabled)
}

#[test]
fn details_shows_what_an_app_tells_of_itself() {
    let mut bench = placed("store-notes", &[shown(&[]), anvil()], &[]);
    let told_by = |bench: &mut Bench| {
        option(bench, "Details");
        read(bench);
        let found = rows(bench);
        leave(bench);
        let wiki = value(&paired(found.clone()), "Wiki").map(String::from);
        (told(found), wiki)
    };
    // Anvil comes first and tells nothing.
    assert_eq!(told_by(&mut bench), (Vec::new(), None));
    bench.press(Key::Down);
    let lines = ["Keep a copy of your saves.", "New", "• Faster lists", "• Fix"].map(String::from);
    assert_eq!(told_by(&mut bench), (lines.into(), Some(format!("{WEB}/wiki"))));
}

#[test]
fn the_list_and_the_card_fetch_nothing() {
    let mut bench = placed("store-notes-idle", &[shown(&["a.png"]), anvil()], &[("a.png", &both())]);
    bench.press(Key::Down);
    bench.press(Key::Up);
    read(&mut bench);
    assert_eq!(asked(&bench), Vec::<String>::new());
    // Details reads the app's file, not its pictures.
    bench.press(Key::Down);
    option(&mut bench, "Details");
    read(&mut bench);
    let links = asked(&bench);
    assert!(links.len() == 1 && links[0].starts_with(DATA_BASE), "{links:?}");
}

#[test]
fn a_lost_file_says_why_and_is_asked_for_again() {
    let mut bench = placed("store-notes-lost", &[Made { name: "Lost Lantern", ..shown(&["a.png"]) }], &[]);
    option(&mut bench, "Details");
    read(&mut bench);
    let [why] = &told(rows(&mut bench))[..] else { panic!("one cause") };
    assert!(why != "…" && !why.is_empty(), "{why}");
    let before = asked(&bench).len();
    leave(&mut bench);
    read(&mut bench);
    bench.press(Key::X);
    read(&mut bench);
    let Top::Notice(notice) = bench.screens().0.body else { panic!("no picture") };
    assert_eq!((notice.title.as_str(), notice.lines[0].text.as_str()), ("Screenshots", why.as_str()));
    assert_eq!(asked(&bench).len(), before + 1);
}

#[test]
fn screenshots_step_and_split_over_both_screens() {
    let app = shown(&["a.png", "b.png", "gone.png"]);
    let mut bench = placed("store-shots", &[app], &[("a.png", &both()), ("b.png", &alone())]);
    bench.press(Key::X);
    read(&mut bench);
    let (top, bottom) = bench.screens();
    assert!(matches!((top.body, bottom.body), (Top::Picture(_), Bottom::Shot(_))));
    bench.press(Key::Y);
    let whole = controls(&mut bench);
    assert_eq!((whole.name.as_str(), whole.position.as_str()), ("The a.png", "1 of 3"));
    assert_eq!((whole.facts[0].as_str(), whole.switch), ("400 × 480", Some(PictureSwitch::Screens)));
    assert_eq!((whole.has_previous, whole.has_next, whole.has_options), (false, true, false));
    bench.press(Key::Right);
    let second = controls(&mut bench);
    assert_eq!((second.name.as_str(), second.facts[0].as_str(), second.switch), ("The b.png", "400 × 240", None));
    bench.press(Key::Right);
    let lost = controls(&mut bench);
    assert_eq!((lost.position.as_str(), lost.facts.len(), lost.has_next), ("3 of 3", 0, false));
    let Top::Notice(why) = bench.screens().0.body else { panic!("a lost picture shows") };
    assert_eq!(why.title, "Screenshot not shown");
    bench.press(Key::B);
    let (top, bottom) = bench.screens();
    assert!(matches!((top.body, bottom.body), (Top::Store(_), Bottom::StorePanel(_))), "X came from the list");
}

#[test]
fn an_app_without_screenshots_says_so() {
    let mut bench = placed("store-shots-none", &[shown(&[])], &[]);
    bench.press(Key::X);
    let none = controls(&mut bench);
    assert_eq!((none.position.as_str(), none.has_previous, none.has_next), ("", false, false));
    let Top::Notice(notice) = bench.screens().0.body else { panic!("a line in their place") };
    assert_eq!(notice.lines[0].text, "This app has no screenshots");
}

#[test]
fn options_counts_screenshots_and_opens_them() {
    let mut bench = placed("store-shots-options", &[shown(&["a.png"]), anvil()], &[("a.png", &both())]);
    bench.press(Key::A);
    assert_eq!(row(&mut bench), ("None".into(), false));
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(row(&mut bench), ("1".into(), true));
    bench.press(Key::B);
    option(&mut bench, "Screenshots");
    read(&mut bench);
    assert!(matches!(bench.screens().0.body, Top::Picture(_)));
    bench.press(Key::B);
    assert_eq!(row(&mut bench), ("1".into(), true));
}
