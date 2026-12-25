use std::io;

use server::platform::{Media, Named};
use server::titles::kept::Build;
use server::titles::listing::{Details, Found, TitleSource};
use ui::Label;
use ui::model::{Bottom, Key, Tab, TitleLine, Top, Touch};

use crate::language;
use crate::nav::tests::on;
use crate::nav::tests::shoulders::together;
use crate::nav::{Flow, TextInput};
use crate::tests::Bench;

/// L and R together open the keyboard.
fn ask(bench: &mut Bench) -> TextInput {
    let Flow::Type(input) = together(bench) else { panic!("no keyboard") };
    input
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
    let input = ask(&mut bench);
    assert_eq!((input.hint, input.initial.as_str()), ("Search", ""));
    bench.nav.typed(&bench.app, Some("  quarry   HUNT ".into()));
    assert_eq!(shown(&mut bench), ("quarry HUNT".into(), true, Some("Clear search".into())));
    assert!(matches!(bench.screens().1.body, Bottom::TitlePanel(_)), "the card shows the result");
    assert_eq!(ask(&mut bench).initial, "quarry HUNT", "the keyboard holds the search so far");
}

#[test]
fn b_clears_the_search_and_the_bottom_line_stops_saying_so() {
    let mut bench = on("titles-search-b", Tab::Titles);
    ask(&mut bench);
    bench.nav.typed(&bench.app, Some("quarry".into()));
    bench.press(Key::B);
    assert_eq!(shown(&mut bench), (String::new(), false, None));
}

#[test]
fn the_control_asks_for_a_search_then_clears_it() {
    let mut bench = on("titles-search-touch", Tab::Titles);
    let Flow::Type(_) = bench.tap(Touch::Search) else { panic!("no keyboard") };
    bench.nav.typed(&bench.app, Some("quarry".into()));
    assert!(shown(&mut bench).1);
    assert!(!matches!(bench.tap(Touch::Search), Flow::Type(_)), "a tap with a search clears it");
    assert_eq!(shown(&mut bench).0, "");
}

#[test]
fn a_cancelled_keyboard_leaves_the_search_and_the_page() {
    let mut bench = on("titles-search-cancel", Tab::Titles);
    ask(&mut bench);
    bench.nav.typed(&bench.app, Some("quarry".into()));
    ask(&mut bench);
    bench.nav.typed(&bench.app, None);
    assert_eq!(shown(&mut bench).0, "quarry", "the search stays");
    assert!(matches!(bench.screens().1.body, Bottom::TitlePanel(_)), "the list stays");
}

#[test]
fn the_chord_changes_a_search_that_is_on_and_b_ends_it() {
    let mut bench = on("titles-search-change", Tab::Titles);
    ask(&mut bench);
    bench.nav.typed(&bench.app, Some("quarry".into()));
    assert_eq!(ask(&mut bench).initial, "quarry", "the keyboard opens on the text so far");
    bench.nav.typed(&bench.app, Some("island".into()));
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
    bench.nav.typed(&bench.app, Some("quarry".into()));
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
    bench.nav.typed(&bench.app, Some("KART dash".into()));
    assert_eq!(rows(&mut bench), ["Dash Karts 7"], "every word, any case, any order");
    assert_eq!(counts(&mut bench), [1, 1, 0, 0, 0, 0, 0]);
    ask(&mut bench);
    bench.nav.typed(&bench.app, Some("zebra".into()));
    assert!(rows(&mut bench).is_empty());
    assert_eq!(counts(&mut bench), [0; 7], "the chips count what the search keeps");
    let (top, _) = bench.screens();
    let Top::Titles(list) = &top.body else { panic!("not the title list") };
    assert_eq!(list.empty, "No match");
    bench.press(Key::B);
    assert_eq!(rows(&mut bench), ["Dash Karts 7"], "B brings the title back");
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
