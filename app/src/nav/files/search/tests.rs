use ui::Label;
use ui::model::{Bottom, Key, Top, Touch};

use crate::language;
use crate::nav::files::actions::Action;
use crate::nav::tests::shoulders::together;
use crate::nav::tests::{at_cursor, choose, listed, on, prompt, select};
use crate::nav::{Flow, TextInput};
use crate::tests::Bench;
use crate::whole::FsExt;

/// Files, listed, on a card with these folders and files.
fn card(name: &str, folders: &[&str], files: &[&str]) -> Bench {
    let mut bench = on(name, ui::model::Tab::Home);
    folders.iter().for_each(|folder| bench.app.sd.mkdirs(&format!("/{folder}")).unwrap());
    files.iter().for_each(|file| bench.app.sd.write_all(&format!("/{file}"), b"data").unwrap());
    bench.tap(Touch::Tab(ui::model::Tab::Files));
    bench.screens();
    bench
}

/// L and R together open the keyboard.
fn ask(bench: &mut Bench) -> TextInput {
    let Flow::Type(input) = together(bench) else { panic!("no keyboard") };
    input
}

/// Types `text`, then lets a frame pass.
fn type_in(bench: &mut Bench, text: &str) {
    bench.nav.typed(&bench.app, Some(text.into()));
    bench.screens();
}

/// The names listed, by byte order.
fn names(bench: &mut Bench) -> Vec<String> {
    let mut found = listed(bench);
    found.sort();
    found
}

/// The search shown, and the bottom line's B.
fn shown(bench: &mut Bench) -> (String, Option<String>) {
    let (top, _) = bench.screens();
    let Top::Files(list) = &top.body else { panic!("not the file list") };
    let back = top.hints.iter().find(|hint| hint.keys.contains(&Key::B)).map(|hint| hint.label.to_string());
    (list.search.clone(), back)
}

#[test]
fn the_chord_opens_the_keyboard_and_the_text_narrows_the_folder() {
    let mut bench = card("search-narrow", &[], &["alpha.txt", "beta.txt", "Alps.txt", "gamma.txt"]);
    let input = ask(&mut bench);
    assert_eq!((input.hint, input.initial.as_str()), ("Search", ""));
    type_in(&mut bench, "AL");
    assert_eq!(names(&mut bench), ["Alps.txt", "alpha.txt"], "case does not matter");
    assert_eq!(shown(&mut bench), ("AL".into(), Some("Clear search".into())));
    let (_, bottom) = bench.screens();
    assert!(matches!(bottom.body, Bottom::FilePanel(panel) if panel.is_searched));
    assert_eq!(ask(&mut bench).initial, "AL", "the keyboard holds the search so far");
}

#[test]
fn the_chord_changes_a_search_that_is_on_and_b_ends_it() {
    let mut bench = card("search-change", &[], &["alpha.txt", "beta.txt", "gamma.txt"]);
    ask(&mut bench);
    type_in(&mut bench, "a");
    assert_eq!(ask(&mut bench).initial, "a", "the keyboard opens on the text so far");
    type_in(&mut bench, "gam");
    assert_eq!(listed(&mut bench), ["gamma.txt"], "the new text replaces the old");
    bench.press(Key::B);
    assert_eq!(names(&mut bench), ["3ds", "alpha.txt", "beta.txt", "gamma.txt"], "B shows the whole folder");
}

#[test]
fn the_view_page_lists_its_rows_without_a_search() {
    let mut bench = card("search-view-rows", &[], &["alpha.txt"]);
    bench.press(Key::Y);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not the View page") };
    let labels: Vec<&str> = grid.cells.iter().map(|cell| cell.label.as_str()).collect();
    let expected = [
        Label::ViewKeyName,
        Label::ViewKeySize,
        Label::ViewKeyDate,
        Label::ViewOrder,
        Label::ViewSizeColumn,
        Label::ViewDateColumn,
        Label::ViewHiddenItems,
    ];
    assert_eq!(labels, expected.map(language::text), "nothing opens a keyboard");
    assert_eq!(grid.cursor, 0, "the first row is the name order");
    let Flow::Stay = bench.press(Key::A) else { panic!("A on the first row opened something") };
}

#[test]
fn a_cancelled_keyboard_changes_nothing() {
    let mut bench = card("search-cancel", &[], &["alpha.txt", "beta.txt"]);
    ask(&mut bench);
    bench.nav.typed(&bench.app, None);
    assert_eq!(names(&mut bench), ["3ds", "alpha.txt", "beta.txt"]);
    assert_eq!(shown(&mut bench).0, "");
}

#[test]
fn b_clears_the_search_before_it_leaves_the_folder() {
    let mut bench = card("search-b", &["box"], &["box/one.txt", "box/two.txt"]);
    select(&mut bench, "box");
    bench.press(Key::A);
    bench.screens();
    assert_eq!(names(&mut bench), ["one.txt", "two.txt"]);
    ask(&mut bench);
    type_in(&mut bench, "tw");
    assert_eq!(listed(&mut bench), ["two.txt"]);
    assert_eq!(shown(&mut bench).1.as_deref(), Some("Clear search"));
    bench.press(Key::B);
    assert_eq!(names(&mut bench), ["one.txt", "two.txt"], "B cleared and stayed in the folder");
    assert_ne!(shown(&mut bench).1.as_deref(), Some("Clear search"));
    bench.press(Key::B);
    bench.screens();
    assert!(listed(&mut bench).iter().any(|name| name == "box"), "a second B goes up");
}

#[test]
fn the_control_asks_for_a_search_then_clears_it() {
    let mut bench = card("search-touch", &[], &["alpha.txt", "beta.txt"]);
    let Flow::Type(_) = bench.tap(Touch::Search) else { panic!("no keyboard") };
    type_in(&mut bench, "beta");
    assert_eq!(listed(&mut bench), ["beta.txt"]);
    assert!(!matches!(bench.tap(Touch::Search), Flow::Type(_)), "a tap with a search clears it");
    assert_eq!(names(&mut bench), ["3ds", "alpha.txt", "beta.txt"]);
}

#[test]
fn no_match_shows_an_empty_list_and_a_way_out() {
    let mut bench = card("search-none", &[], &["alpha.txt"]);
    ask(&mut bench);
    type_in(&mut bench, "zebra");
    assert!(listed(&mut bench).is_empty());
    assert_eq!(shown(&mut bench), ("zebra".into(), Some("Clear search".into())));
    bench.press(Key::B);
    assert_eq!(names(&mut bench), ["3ds", "alpha.txt"]);
}

#[test]
fn a_search_stays_through_a_new_listing_and_ends_in_another_folder() {
    let mut bench = card("search-folder", &["box"], &["alpha.txt", "beta.txt"]);
    ask(&mut bench);
    type_in(&mut bench, "a");
    choose(&mut bench, "alpha.txt", Action::Refresh);
    bench.screens();
    assert_eq!(names(&mut bench), ["alpha.txt", "beta.txt"], "the search narrows what a new listing brings");
    assert_eq!(shown(&mut bench).0, "a");
    ask(&mut bench);
    type_in(&mut bench, "box");
    bench.press(Key::A);
    bench.screens();
    assert_eq!(shown(&mut bench).0, "", "a folder opened leaves the search");
}

#[test]
fn marks_the_search_hides_are_dropped() {
    let mut bench = card("search-marks", &[], &["alpha.txt", "beta.txt"]);
    select(&mut bench, "alpha.txt");
    bench.press(Key::Select);
    assert_eq!(bench.nav.files.manager.marked.len(), 1);
    ask(&mut bench);
    type_in(&mut bench, "beta");
    assert!(bench.nav.files.manager.marked.is_empty(), "nothing hidden stays ticked");
}

#[test]
fn a_paste_sees_the_names_a_search_hides() {
    let mut bench = card("search-paste", &["box"], &["a.txt", "b.txt", "box/a.txt", "box/b.txt"]);
    choose(&mut bench, "a.txt", Action::Copy);
    select(&mut bench, "box");
    bench.press(Key::A);
    bench.screens();
    ask(&mut bench);
    type_in(&mut bench, "b");
    assert_eq!(listed(&mut bench), ["b.txt"]);
    assert_eq!(at_cursor(&mut bench), "b.txt");
    choose(&mut bench, "b.txt", Action::Paste);
    assert_eq!(prompt(&mut bench).name, "a.txt", "the hidden a.txt is taken all the same");
}
