//! Titles' menu leads to the row's app in the Store.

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
    bench.nav.store.search_for("anvil");
    on_title(&mut bench, EMBER);
    bench.press(Key::A);
    assert_eq!(way(&mut bench), ("Show in Store".into(), String::new()));
    bench.tap(Touch::Row(1));
    assert_eq!(detailed(&mut bench), "Ember Player");
    bench.press(Key::B);
    let shown = list(&mut bench);
    assert_eq!((shown.filter, shown.search.as_str(), shown.rows.total), (StoreFilter::All, "", ROWS.len()));
    assert_eq!(card(&mut bench).name(), "Ember Player");
}
