//! What the pages are told, and what the tab holds.

use std::fmt::Write as _;

use server::store::homebrew::View;
use server::store::{CheckState, Filter};

use super::games::{BRASS, gamed, place};
use super::*;
use crate::tests::wait_until;

/// Rows of made-up tables as long as the published ones.
const APPS: usize = 420;
const GAMES: usize = 7_640;
/// The most a section holds beside the tables' own rows.
const HOMEBREW_BYTES: usize = 48 << 10;
const GAMES_BYTES: usize = 48 << 10;

/// The apps as the pages would list them.
fn told(bench: &Bench) -> Vec<usize> {
    let share = bench.app.state.shelf().share();
    let counts = share.apps.expect("read apps").narrow(&View::default()).counts;
    Filter::of(server::store::Section::Homebrew).iter().map(|filter| counts.of(*filter)).collect()
}

#[test]
fn the_pages_hear_of_the_apps_with_no_tab_shown() {
    let mut bench = Bench::new("store-told", Some(&unchecked()));
    stock(&bench, &ROWS);
    assert!(bench.app.state.shelf().share().apps.is_none());
    // The first tick reads the card; the next takes it.
    bench.nav.tick(&bench.app, true);
    bench.nav.tick(&bench.app, true);
    assert_eq!((bench.nav.tab, told(&bench)), (Tab::Home, vec![7, 3, 1, 1, 0]));
    let share = bench.app.state.shelf().share();
    assert_eq!((share.homebrew, share.games), (CheckState::Never, CheckState::Never));
    bench.app.homebrew.mark_checking();
    bench.nav.tick(&bench.app, true);
    let share = bench.app.state.shelf().share();
    assert_eq!((share.homebrew, share.games), (CheckState::Checking, CheckState::Checking), "within one tick");
    relist(&bench, &[app(ANVIL, "2.4.1")]);
    bench.nav.tick(&bench.app, true);
    assert_eq!(told(&bench), [7, 2, 0, 1, 0], "an install, and one gone");
}

#[test]
fn a_titles_search_changes_nothing_the_store_or_the_pages_see() {
    let mut bench = stocked("store-titles-search");
    bench.tap(Touch::Tab(Tab::Titles));
    let chord = crate::buttons::Buttons::L | crate::buttons::Buttons::R;
    let none = crate::buttons::Buttons::empty();
    bench.keys(&crate::nav::Keys::new(chord, chord, chord, (none, 0), None).with_chord(true));
    bench.nav.typed(&bench.app, Some("nothing is named so".into()));
    let Top::Titles(titles) = bench.screens().0.body else { panic!("not Titles") };
    assert!(titles.counts.iter().all(|count| *count == 0), "the search leaves no title");
    settle(&mut bench);
    assert_eq!(told(&bench), [7, 3, 1, 1, 0]);
    assert_eq!(bench.app.state.shelf().share().homebrew, CheckState::Never);
    bench.tap(Touch::Tab(Tab::Store));
    assert_eq!(list(&mut bench).counts, [7, 3, 1, 1, 0]);
}

#[test]
fn the_games_are_read_before_the_tab_opens_and_not_by_opening_it() {
    let mut bench = Bench::new("store-unseen", Some(&unchecked()));
    // A cursor that rests on the way would read.
    bench.hold_clock();
    place(&bench);
    bench.list_versioned([(ANVIL, 0)], Media::Sd);
    settle(&mut bench);
    bench.press(Key::R);
    wait_until(
        || {
            settle(&mut bench);
            bench.nav.titles.has_read()
        },
        "the start scan never ended",
    );
    settle(&mut bench);
    let begun = Begun::from_now(&bench);
    bench.nav.tab = Tab::Store;
    bench.nav.store.show_at(1);
    let Top::Store(shown) = bench.screens().0.body else { panic!("not the Store") };
    assert_eq!(shown.rows.rows[0].name, "Amber Hollow", "its first frame has the rows");
    assert!(begun.is(&bench, 0), "a visit reads");
}

/// A games table of `GAMES` made-up rows.
fn long_table() -> Vec<String> {
    let row = |at: usize| {
        let id = 0x0004_0000_0100_0000_u64 + ((at as u64) << 8);
        format!("{id:016X}\tgame\t\t\t15000\tpuzzle\t\ten\tcard\tMade-up game number {at}\tOwlfeather\t")
    };
    (0..GAMES).map(row).collect()
}

#[test]
fn tables_as_long_as_the_published_ones_hold_little() {
    let bench = Bench::new("store-memory", Some(&unchecked()));
    let mut apps = String::new();
    for at in 0..APPS {
        writeln!(apps, "Made-up app {at}\t1.0\t2026-01-02\t\t\tPat\tgame|utility\tmit\t{at}\tA test.\t{APP}\t")
            .unwrap();
    }
    bench.app.sd.write_all(RELEASES_FILE, format!("{HEADER}\n{apps}").as_bytes()).unwrap();
    let rows = long_table();
    bench.place_games(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    bench.list_versioned([(ANVIL, 0)], Media::Sd);
    let mut bench = opened(bench);
    assert_eq!(list(&mut bench).rows.total, APPS);
    bench.press(Key::Select);
    assert_eq!(list(&mut bench).rows.total, GAMES);
    let [homebrew, games] = bench.nav.store.bytes();
    assert!(homebrew < HOMEBREW_BYTES && games < GAMES_BYTES, "homebrew {homebrew}, games {games}");
}

#[test]
fn an_unseen_games_list_follows_play_later() {
    let mut bench = gamed("store-unseen-later");
    bench.tap(Touch::Tab(Tab::Home));
    let none = server::games::TitleIds::default();
    play_later::add(bench.app.sd.as_ref(), BRASS, "Brass", 1, &none).unwrap();
    settle(&mut bench);
    bench.nav.tab = Tab::Store;
    let Top::Store(shown) = bench.screens().0.body else { panic!("not the Store") };
    assert_eq!(shown.counts[3], 1, "read while the tab was hidden");
}
