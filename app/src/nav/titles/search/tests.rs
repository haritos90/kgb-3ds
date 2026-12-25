use std::io;
use std::sync::Arc;

use server::config::{Order, SortKey};
use server::platform::{Media, Named};
use server::titles::kept::Build;
use server::titles::listing::{Details, Found, TitleSource};
use ui::Label;
use ui::model::{Bottom, Key, KeyAction, Tab, TitleLine, Top, Touch};

use crate::language;
use crate::nav::Flow;
use crate::nav::files::edit::tests::{keyboard, row_of, type_by_touch};
use crate::nav::tests::shoulders::together;
use crate::nav::tests::{finish_typing, on, typed_line};
use crate::nav::titles::launch::tests::{HOMEBREW_CHIP, program};
use crate::tests::Bench;
use crate::whole::FsExt;

/// L and R together open the keys on this text.
fn ask(bench: &mut Bench) -> String {
    together(bench);
    let (hint, text) = typed_line(bench).expect("the keys");
    assert_eq!(hint, "Search");
    text
}

/// The search shown, and the bottom line's B.
fn shown(bench: &mut Bench) -> (String, bool, Option<String>) {
    let (top, bottom) = bench.screens();
    let (Top::Titles(list), Bottom::TitlePanel(panel)) = (&top.body, &bottom.body) else { panic!("not the card") };
    let back = top.hints.iter().find(|hint| hint.keys.contains(&Key::B)).map(|hint| hint.label.to_string());
    (list.search.clone(), panel.is_searched, back)
}

#[test]
fn the_chord_opens_the_keyboard_and_the_text_narrows_by_words() {
    let mut bench = on("titles-search-chord", Tab::Titles);
    assert_eq!(ask(&mut bench), "");
    finish_typing(&mut bench, "  quarry   HUNT ");
    assert_eq!(shown(&mut bench), ("quarry HUNT".into(), true, Some("Clear search".into())));
    assert!(matches!(bench.screens().1.body, Bottom::TitlePanel(_)), "the card shows the result");
    assert_eq!(ask(&mut bench), "quarry HUNT", "the keyboard holds the search so far");
}

#[test]
fn b_clears_the_search_and_the_bottom_line_stops_saying_so() {
    let mut bench = on("titles-search-b", Tab::Titles);
    ask(&mut bench);
    finish_typing(&mut bench, "quarry");
    bench.press(Key::B);
    assert_eq!(shown(&mut bench), (String::new(), false, None));
}

#[test]
fn the_control_asks_for_a_search_then_clears_it() {
    let mut bench = on("titles-search-touch", Tab::Titles);
    bench.tap(Touch::Search);
    finish_typing(&mut bench, "quarry");
    assert!(shown(&mut bench).1);
    bench.tap(Touch::Search);
    assert!(typed_line(&bench).is_none(), "a tap with a search clears it");
    assert_eq!(shown(&mut bench).0, "");
}

#[test]
fn a_cancelled_keyboard_leaves_the_search_and_the_page() {
    let mut bench = on("titles-search-cancel", Tab::Titles);
    ask(&mut bench);
    finish_typing(&mut bench, "quarry");
    ask(&mut bench);
    bench.press(Key::B);
    assert_eq!(shown(&mut bench).0, "quarry", "the search stays");
    assert!(matches!(bench.screens().1.body, Bottom::TitlePanel(_)), "the list stays");
}

#[test]
fn the_chord_changes_a_search_that_is_on_and_b_ends_it() {
    let mut bench = on("titles-search-change", Tab::Titles);
    ask(&mut bench);
    finish_typing(&mut bench, "quarry");
    assert_eq!(ask(&mut bench), "quarry", "the keyboard opens on the text so far");
    finish_typing(&mut bench, "island");
    assert_eq!(shown(&mut bench).0, "island", "the new text replaces the old");
    bench.press(Key::B);
    assert_eq!(shown(&mut bench), (String::new(), false, None), "B clears it");
}

#[test]
fn the_view_page_lists_its_rows_without_a_search() {
    let mut bench = on("titles-view-rows", Tab::Titles);
    bench.press(Key::Y);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not the View page") };
    let labels: Vec<&str> = grid.cells.iter().map(|cell| cell.label.as_str()).collect();
    let expected = [
        Label::ViewKeyName,
        Label::ViewKeyInstallDate,
        Label::ViewKeySize,
        Label::ViewOrder,
        Label::ViewPartsColumn,
        Label::ViewRegionColumn,
        Label::ViewVersionColumn,
        Label::ViewSizeColumn,
    ];
    assert_eq!(labels, expected.map(language::text), "nothing opens a keyboard");
    assert_eq!(grid.cursor, 0, "the first row is the name order");
    let Flow::Stay = bench.press(Key::A) else { panic!("A on the first row opened something") };
}

#[test]
fn the_search_stays_while_another_tab_is_shown() {
    let mut bench = on("titles-search-tabs", Tab::Titles);
    ask(&mut bench);
    finish_typing(&mut bench, "quarry");
    bench.tap(Touch::Tab(Tab::Home));
    bench.tap(Touch::Tab(Tab::Titles));
    assert_eq!(shown(&mut bench).0, "quarry");
}

/// The names of the title rows, sections left out.
fn rows(bench: &mut Bench) -> Vec<String> {
    let (top, _) = bench.screens();
    let Top::Titles(list) = &top.body else { panic!("not the title list") };
    let titles = list.rows.rows.iter().filter_map(|line| match line {
        TitleLine::Title(row) => Some(row.name.clone()),
        TitleLine::Section { .. } => None,
    });
    titles.collect()
}

#[test]
fn the_search_narrows_the_rows_by_name_and_counts_what_it_keeps() {
    let mut bench = on("titles-search-rows", Tab::Home);
    list_one(&bench, "Dash Karts 7");
    bench.tap(Touch::Tab(Tab::Titles));
    assert_eq!(rows(&mut bench), ["Dash Karts 7"], "the title shows with no search");
    ask(&mut bench);
    finish_typing(&mut bench, "KART dash");
    assert_eq!(rows(&mut bench), ["Dash Karts 7"], "every word, any case, any order");
    assert_eq!(counts(&mut bench), [1, 1, 0, 0, 0, 0, 0]);
    ask(&mut bench);
    finish_typing(&mut bench, "zebra");
    assert!(rows(&mut bench).is_empty());
    assert_eq!(counts(&mut bench), [0; 7], "the chips count what the search keeps");
    let (top, _) = bench.screens();
    let Top::Titles(list) = &top.body else { panic!("not the title list") };
    assert_eq!(list.empty, "No match");
    bench.press(Key::B);
    assert_eq!(rows(&mut bench), ["Dash Karts 7"], "B brings the title back");
}

/// Titles with a game and two programs on the card.
fn three(name: &str) -> Bench {
    let mut bench = on(name, Tab::Home);
    for path in ["/3ds/Karting.3dsx", "/3ds/Quarry.3dsx"] {
        bench.app.sd.mkdirs("/3ds").unwrap();
        bench.app.sd.write_all(path, &program()).unwrap();
    }
    list_one(&bench, "Dash Karts 7");
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    assert_eq!(rows(&mut bench), ["Dash Karts 7", "Karting.3dsx", "Quarry.3dsx"]);
    bench
}

#[test]
fn a_key_narrows_the_rows_already_built_and_builds_none() {
    let mut bench = three("titles-search-built");
    let built = bench.nav.titles.every_look.clone();
    let is_built_once = |bench: &Bench| {
        let looks = &bench.nav.titles.every_look;
        looks.len() == built.len() && looks.iter().zip(&built).all(|(now, first)| Arc::ptr_eq(now, first))
    };
    ask(&mut bench);
    for (key, expected) in [("k", ["Dash Karts 7", "Karting.3dsx"].as_slice()), ("arti", &["Karting.3dsx"])] {
        type_by_touch(&mut bench, key);
        assert_eq!(rows(&mut bench), expected);
        assert!(is_built_once(&bench), "{key} built the list again");
    }
    for _ in 0..5 {
        let back = row_of(&keyboard(&mut bench), KeyAction::Backspace);
        bench.tap(Touch::Row(back));
        bench.screens();
    }
    assert_eq!(rows(&mut bench), ["Dash Karts 7", "Karting.3dsx", "Quarry.3dsx"], "in the order they had");
    assert!(is_built_once(&bench), "Backspace built the list again");
    bench.press(Key::B);
    bench.tap(Touch::Filter(HOMEBREW_CHIP));
    assert_eq!(rows(&mut bench), ["Karting.3dsx", "Quarry.3dsx"]);
    assert!(is_built_once(&bench), "a filter built the list again");
}

#[test]
fn programs_a_search_hides_are_there_after_the_list_is_built_again() {
    let mut bench = three("titles-search-rebuilt");
    ask(&mut bench);
    finish_typing(&mut bench, "karts");
    assert_eq!(rows(&mut bench), ["Dash Karts 7"]);
    bench.nav.titles.view.order = Order { is_descending: true, ..Order::by(SortKey::Name) };
    assert_eq!(rows(&mut bench), ["Dash Karts 7"]);
    bench.press(Key::B);
    assert_eq!(rows(&mut bench), ["Dash Karts 7", "Quarry.3dsx", "Karting.3dsx"]);
}

/// The chips' counts.
fn counts(bench: &mut Bench) -> [usize; 7] {
    let (top, _) = bench.screens();
    let Top::Titles(list) = &top.body else { panic!("not the title list") };
    list.counts
}

/// A console with one SD game.
struct One;

const GAME: Build = Build { id: 0x0004_0000_0012_6300, media: Media::Sd, version: 0, size: 1 << 20 };

impl TitleSource for One {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        Ok([GAME].into_iter().filter(|build| build.media == media).collect())
    }

    fn build(&self, _id: u64, _media: Media) -> io::Result<Option<Build>> {
        Ok(Some(GAME))
    }

    fn named(&self, _build: &Build) -> io::Result<Named> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn details(&self, _build: &Build) -> Details {
        Details::default()
    }
}

/// Lists the one game and names it `name`.
fn list_one(bench: &Bench, name: &str) {
    let listing = bench.app.plat.listing();
    listing.list(&One, None).unwrap();
    let task = listing.next().expect("a reading to take");
    listing.take(&task, Found::Named(Some(Named { name: name.into(), ..Named::default() })));
}
