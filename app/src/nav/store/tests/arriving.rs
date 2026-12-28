//! Titles' menu leads to the row's app in the Store.

use super::games::{DUSK, gamed};
use super::*;

/// Homebrew's place among the filters of Titles.
const HOMEBREW_CHIP: usize = 6;

/// Titles' Homebrew list, the cursor on the unnamed title `id`.
fn on_title(bench: &mut Bench, id: u64) {
    let name = format!("Title {id:016X}");
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(HOMEBREW_CHIP));
    for _ in 0..ROWS.len() {
        let Bottom::TitlePanel(panel) = bench.screens().1.body else { panic!("not the title's card") };
        if panel.item.is_some_and(|item| item.name == name) {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("no row named {name}");
}

/// The menu's second row: its name and value.
fn way(bench: &mut Bench) -> (String, String) {
    let row = menu(bench).rows.rows.swap_remove(1);
    (row.name, row.value)
}

/// The name on the Store's Details page.
fn detailed(bench: &mut Bench) -> String {
    bench.screens();
    bench.screens();
    let Bottom::Pager(page) = bench.screens().1.body else { panic!("not Details") };
    page.name
}

#[test]
fn an_outdated_title_is_updated_in_the_store() {
    let mut bench = stocked("arriving-update");
    on_title(&mut bench, ANVIL);
    bench.press(Key::A);
    assert_eq!(way(&mut bench), ("Update".into(), "2.4.1".into()));
    bench.tap(Touch::Row(1));
    assert_eq!(detailed(&mut bench), "Anvil Backup");
    bench.press(Key::A);
    let sheet = bench.screens().1.prompt.expect("a sheet");
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Update?", "Anvil Backup 2.3.0 → 2.4.1"));
}

#[test]
fn a_current_title_is_shown_past_a_filter_and_a_search() {
    let mut bench = stocked("arriving-current");
    show(&mut bench, StoreFilter::Updates);
    search(&mut bench, "anvil");
    on_title(&mut bench, EMBER);
    bench.press(Key::A);
    assert_eq!(way(&mut bench), ("Show in Homebrew".into(), String::new()));
    bench.tap(Touch::Row(1));
    assert_eq!(bench.nav.tab, Tab::Homebrew);
    assert_eq!(detailed(&mut bench), "Ember Player");
    bench.press(Key::B);
    let shown = list(&mut bench);
    assert_eq!((shown.filter, shown.search.as_str(), shown.rows.total), (StoreFilter::All, "", ROWS.len()));
    assert_eq!(card(&mut bench).name(), "Ember Player");
}

/// The value beside `label` in the title's Details.
fn told(bench: &mut Bench, label: &str) -> Option<String> {
    bench.press(Key::X);
    let mut found = None;
    for _ in 0..4 {
        let Top::Properties(page) = bench.screens().0.body else { panic!("not Details") };
        found = found.or(page.rows.rows.into_iter().find_map(|row| match row {
            FactRow::Fact { label: known, value, .. } if known == label => Some(value),
            _ => None,
        }));
        bench.press(Key::Right);
    }
    bench.press(Key::B);
    found
}

#[test]
fn a_title_the_store_lacks_says_so_once_a_table_is_kept() {
    let lone = 0x0004_0000_0F7A_0900;
    let mut bench = Bench::new("arriving-unlisted", Some(&unchecked()));
    bench.read_titles(&[app(lone, "1.0.0")]);
    bench = opened(bench);
    on_title(&mut bench, lone);
    assert_eq!(told(&mut bench, "Latest").as_deref(), Some("—"), "no table to look in");
    stock(&bench, &ROWS);
    relist(&bench, &[app(ANVIL, "2.3.0"), app(lone, "1.0.0")]);
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    on_title(&mut bench, lone);
    assert_eq!(told(&mut bench, "Latest").as_deref(), Some("Not in Homebrew"));
    on_title(&mut bench, ANVIL);
    assert_eq!(told(&mut bench, "Latest").as_deref(), Some("2.4.1"));
}

#[test]
fn a_listed_game_jumps_from_titles_to_store_details() {
    let mut bench = gamed("arriving-game");
    bench.read_titles(&[app(DUSK, "1.0.0")]);
    settle(&mut bench);
    show(&mut bench, StoreFilter::NotInstalled);
    search(&mut bench, "amber");
    list(&mut bench);
    bench.tap(Touch::Tab(Tab::Titles));
    settle(&mut bench);
    bench.press(Key::A);
    assert_eq!(way(&mut bench), ("Show in Store".into(), String::new()));
    bench.tap(Touch::Row(1));
    assert_eq!(bench.nav.tab, Tab::Store);
    crate::tests::wait_until(
        || matches!(bench.screens().1.body, Bottom::Pager(page) if page.name == "Dusk Ferry"),
        "game details",
    );
    bench.press(Key::B);
    assert_eq!(card(&mut bench).name(), "Dusk Ferry");
    assert_eq!(list(&mut bench).search, "");
}

#[test]
fn show_game_never_flashes_previous_game_details_while_seeking() {
    let mut bench = gamed("arriving-game-no-flash");
    bench.read_titles(&[app(DUSK, "1.0.0")]);
    settle(&mut bench);
    show(&mut bench, StoreFilter::NotInstalled);
    search(&mut bench, "amber");
    list(&mut bench);
    assert_eq!(card(&mut bench).name(), "Amber Hollow");
    bench.tap(Touch::Tab(Tab::Titles));
    settle(&mut bench);
    bench.press(Key::A);
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.tap(Touch::Row(1));
    assert_eq!(bench.nav.tab, Tab::Store);
    let (top, bottom) = bench.screens();
    let Bottom::Pager(page) = bottom.body else { panic!("not Details pager") };
    assert_ne!(page.name, "Amber Hollow", "must not flash stale game name");
    let Top::Properties(props) = top.body else { panic!("not Details properties") };
    assert!(props.rows.rows.is_empty(), "must not flash stale game facts");
    bench.fake.is_full.store(false, Ordering::Relaxed);
    crate::tests::wait_until(
        || matches!(bench.screens().1.body, Bottom::Pager(page) if page.name == "Dusk Ferry"),
        "target game details",
    );
}

#[test]
fn closing_homebrew_details_keeps_pending_store_seek_alive() {
    let mut bench = gamed("arriving-seek-cross-tab");
    stock(&bench, &ROWS);
    relist(&bench, &[app(DUSK, "1.0.0")]);
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    bench.tap(Touch::Tab(Tab::Homebrew));
    list(&mut bench);
    bench.tap(Touch::Tab(Tab::Store));
    show(&mut bench, StoreFilter::NotInstalled);
    search(&mut bench, "amber");
    list(&mut bench);
    bench.tap(Touch::Tab(Tab::Titles));
    settle(&mut bench);
    bench.press(Key::A);
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.tap(Touch::Row(1));
    assert_eq!(bench.nav.tab, Tab::Store);
    // Visit Homebrew Details and press B while Store still seeks.
    bench.tap(Touch::Tab(Tab::Homebrew));
    bench.press(Key::A);
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Pager(_)), "Homebrew Details opened");
    bench.press(Key::B);
    bench.fake.is_full.store(false, Ordering::Relaxed);
    bench.tap(Touch::Tab(Tab::Store));
    assert!(matches!(bench.screens().1.body, Bottom::Pager(_)), "Store Details stays open while seeking");
    crate::tests::wait_until(
        || matches!(bench.screens().1.body, Bottom::Pager(page) if page.name == "Dusk Ferry"),
        "Store seek resolves after Homebrew Details closes",
    );
}
