//! The Homebrew and Store tabs, and their independent views.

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
    for (tab, way) in [
        (Tab::Homebrew, Toward::Right),
        (Tab::Store, Toward::Right),
        (Tab::System, Toward::Right),
        (Tab::Music, Toward::Left),
    ] {
        bench.tap(Touch::Tab(tab));
        assert_eq!((bench.screens().1.tab, toward(&mut bench)), (tab, Some(way)));
    }
}

/// Both tables on the card, Homebrew open.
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
fn homebrew_and_store_keep_their_choices_while_the_other_shows() {
    let mut bench = both("store-sections");
    show(&mut bench, StoreFilter::Installed);
    view(&mut bench, "Popularity (stars)");
    bench.press(Key::Down);
    let homebrew = left(&mut bench);
    let wanted =
        (StoreSection::Homebrew, StoreFilter::Installed, String::new(), "Popularity ↓".into(), "2 of 3".into());
    assert_eq!(homebrew, wanted);
    // Without added stores, SELECT is a no-op on Homebrew.
    bench.press(Key::Select);
    assert_eq!(left(&mut bench), homebrew);
    bench.tap(Touch::Tab(Tab::Store));
    let first = left(&mut bench);
    assert_eq!((first.1, first.3.as_str(), first.4), (StoreFilter::All, "Name ↑", format!("1 of {ALL}")));
    show(&mut bench, StoreFilter::NotInstalled);
    search(&mut bench, "game 1");
    list(&mut bench);
    (0..3).for_each(|_| drop(bench.press(Key::Down)));
    let games = left(&mut bench);
    assert_eq!((games.2.as_str(), games.4.as_str()), ("game 1", "4 of 15"));
    // SELECT is a no-op on Store too.
    bench.press(Key::Select);
    assert_eq!(left(&mut bench), games);
    for _ in 0..2 {
        bench.tap(Touch::Tab(Tab::Homebrew));
        assert_eq!(left(&mut bench), homebrew);
        bench.tap(Touch::Tab(Tab::Store));
        assert_eq!(left(&mut bench), games);
    }
}

#[test]
fn homebrew_view_offers_store_picker_without_games() {
    let mut bench = both("store-section-page");
    choose_view(&mut bench, "Store");
    let page = menu(&mut bench);
    let rows: Vec<(&str, Opens)> = page.rows.rows.iter().map(|row| (row.name.as_str(), row.opens)).collect();
    let wanted = [("Universal-DB", Opens::Value(true)), ("Add a store", Opens::Page)];
    assert_eq!(rows, wanted);
    assert_eq!((page.title.as_str(), page.note.as_str()), ("Store", "View"));
    bench.press(Key::B);
    let cells = grid(&mut bench).cells;
    assert_eq!((cells[0].label.as_str(), cells[0].value.as_str()), ("Store", "Universal-DB"));
    bench.press(Key::B);
    assert_eq!(list(&mut bench).section, StoreSection::Homebrew);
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
fn both_tabs_keep_their_own_open_pages_independently() {
    let mut bench = gamed("store-visit");
    stock(&bench, &ROWS);
    bench.press(Key::A);
    assert_eq!(menu(&mut bench).title, "Amber Hollow");
    bench.tap(Touch::Tab(Tab::Homebrew));
    bench.press(Key::Y);
    assert_eq!(grid(&mut bench).cells[0].label, "Store");
    bench.tap(Touch::Tab(Tab::Store));
    assert_eq!(menu(&mut bench).title, "Amber Hollow");
    bench.press(Key::B);
    assert_eq!(list(&mut bench).section, StoreSection::Games);
    bench.tap(Touch::Tab(Tab::Homebrew));
    assert_eq!(grid(&mut bench).cells[0].label, "Store");
}
