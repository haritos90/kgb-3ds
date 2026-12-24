//! The tab in the bar, and its two sections.

use ui::model::{Opens, StoreSection};
use ui::slide::{Toward, Turn};

use super::games::{ALL, gamed, place};
use super::*;

#[test]
fn seven_tabs_turn_in_the_bars_order_by_l_r_and_touch() {
    let mut bench = Bench::new("store-tabs", Some(&answered()));
    let toward = |bench: &mut Bench| bench.nav.take_turn().and_then(Turn::toward);
    assert_eq!(Tab::ALL.len(), 7);
    for tab in Tab::ALL.iter().cycle().skip(1).take(Tab::ALL.len()) {
        bench.press(Key::R);
        assert_eq!((bench.nav.tab, toward(&mut bench)), (*tab, Some(Toward::Right)));
    }
    for tab in Tab::ALL.iter().rev().take(Tab::ALL.len()) {
        bench.press(Key::L);
        assert_eq!((bench.nav.tab, toward(&mut bench)), (*tab, Some(Toward::Left)));
    }
    assert_eq!(bench.nav.tab, Tab::Home);
    for (tab, way) in [(Tab::Store, Toward::Right), (Tab::System, Toward::Right), (Tab::Music, Toward::Left)] {
        bench.tap(Touch::Tab(tab));
        assert_eq!((bench.screens().1.tab, toward(&mut bench)), (tab, Some(way)));
    }
}

/// Both tables on the card, the Store open.
fn both(name: &str) -> Bench {
    let bench = Bench::new(name, Some(&unchecked()));
    stock(&bench, &ROWS);
    place(&bench);
    opened(bench)
}

/// The section, its filter, search, sort and place.
fn left(bench: &mut Bench) -> (StoreSection, StoreFilter, String, String, String) {
    let shown = list(bench);
    (shown.section, shown.filter, shown.search, shown.summary, panel(bench).position)
}

#[test]
fn each_section_keeps_its_choices_while_the_other_shows() {
    let mut bench = both("store-sections");
    show(&mut bench, StoreFilter::Installed);
    view(&mut bench, "Popularity (stars)");
    bench.press(Key::Down);
    let homebrew = left(&mut bench);
    let wanted =
        (StoreSection::Homebrew, StoreFilter::Installed, String::new(), "Popularity ↓".into(), "2 of 3".into());
    assert_eq!(homebrew, wanted);
    bench.press(Key::Select);
    let first = left(&mut bench);
    assert_eq!((first.1, first.3.as_str(), first.4), (StoreFilter::All, "Name ↑", format!("1 of {ALL}")));
    show(&mut bench, StoreFilter::NotInstalled);
    search(&mut bench, "game 1");
    list(&mut bench);
    (0..3).for_each(|_| drop(bench.press(Key::Down)));
    let games = left(&mut bench);
    assert_eq!((games.2.as_str(), games.4.as_str()), ("game 1", "4 of 15"));
    for _ in 0..2 {
        bench.press(Key::Select);
        assert_eq!(left(&mut bench), homebrew);
        bench.press(Key::Select);
        assert_eq!(left(&mut bench), games);
    }
}

#[test]
fn views_first_row_opens_the_sections() {
    let mut bench = both("store-section-page");
    choose_view(&mut bench, "Section");
    let page = menu(&mut bench);
    let rows: Vec<(&str, Opens)> = page.rows.rows.iter().map(|row| (row.name.as_str(), row.opens)).collect();
    let wanted = [("Homebrew", Opens::Value(true)), ("Games", Opens::Value(false)), ("Add a store", Opens::Page)];
    assert_eq!(rows, wanted);
    assert_eq!((page.title.as_str(), page.note.as_str()), ("Section", "View"));
    bench.press(Key::Down);
    bench.press(Key::A);
    let cells = grid(&mut bench).cells;
    assert_eq!((cells[0].value.as_str(), cells.len()), ("Games", 9), "View now names the section's own rows");
    bench.press(Key::B);
    assert_eq!(list(&mut bench).section, StoreSection::Games);
    choose_view(&mut bench, "Section");
    bench.press(Key::B);
    bench.press(Key::B);
    assert_eq!(list(&mut bench).section, StoreSection::Games, "B changes nothing");
}

#[test]
fn select_acts_on_the_list_alone() {
    let mut bench = both("store-select");
    for key in [Key::X, Key::Y, Key::A] {
        bench.press(key);
        bench.press(Key::Select);
        bench.press(Key::B);
        assert_eq!(list(&mut bench).section, StoreSection::Homebrew, "{key:?}");
    }
}

#[test]
fn the_tab_keeps_its_section_and_page_through_other_tabs() {
    let mut bench = gamed("store-visit");
    bench.press(Key::A);
    bench.press(Key::R);
    bench.press(Key::L);
    assert_eq!(menu(&mut bench).title, "Amber Hollow");
    bench.press(Key::B);
    assert_eq!(list(&mut bench).section, StoreSection::Games);
}
