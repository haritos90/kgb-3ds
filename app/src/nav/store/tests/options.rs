//! Options and Details, tied to the row they opened on.

use server::games::play_later;
use ui::model::StoreCheck;

use super::games::{BRASS, gamed, place, select};
use super::*;

/// The games on Play later, by ID.
fn marked(bench: &Bench) -> Vec<u64> {
    play_later::entries(bench.app.sd.as_ref()).unwrap().into_iter().map(|entry| entry.id).collect()
}

/// Opens Options on the row, or its Details.
fn open(bench: &mut Bench, page: &str) {
    if page == "options" {
        bench.press(Key::A);
    } else {
        option(bench, "Details");
    }
}

fn is_panel(bench: &mut Bench) -> bool {
    list(bench);
    matches!(bench.screens().1.body, Bottom::StorePanel(_))
}

/// Anvil and Ember, each with a newer version.
fn outdated(name: &str) -> Bench {
    let mut bench = stocked(name);
    relist(&bench, &[app(ANVIL, "2.3.0"), app(EMBER, "4.0.0")]);
    bench.nav.titles.reload();
    settle(&mut bench);
    bench
}

/// Anvil is updated behind the open page.
fn update_anvil(bench: &mut Bench) {
    relist(bench, &[app(ANVIL, "2.4.1"), app(EMBER, "4.0.0")]);
    bench.nav.titles.reload();
    settle(bench);
}

#[test]
fn options_name_their_app_and_act_on_it() {
    let mut bench = outdated("store-options-app");
    bench.press(Key::A);
    let shown = menu(&mut bench);
    assert_eq!((shown.title.as_str(), shown.note.as_str()), ("Anvil Backup", "Options"));
    assert_eq!(at_cursor(&mut bench), "Details");
    bench.press(Key::Down);
    assert_eq!(at_cursor(&mut bench), "Update");
    update_anvil(&mut bench);
    assert_eq!(at_cursor(&mut bench), "Install again");
    bench.press(Key::A);
    let sheet = bench.screens().1.prompt.expect("a sheet");
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Install again?", "Anvil Backup 2.4.1"));
}

#[test]
fn a_page_closes_once_its_app_left_the_list() {
    for title in ["options", "details"] {
        let mut bench = outdated(&format!("store-{title}-gone"));
        show(&mut bench, StoreFilter::Updates);
        assert_eq!(card(&mut bench).name(), "Anvil Backup");
        open(&mut bench, title);
        update_anvil(&mut bench);
        assert!(is_panel(&mut bench), "{title} never move to Ember");
        assert_eq!(names(&mut bench), named(&[("Ember Player", Standing::Update)]));
    }
}

#[test]
fn a_page_closes_once_its_game_left_the_list() {
    for title in ["options", "details"] {
        let mut bench = gamed(&format!("games-{title}-gone"));
        select(&mut bench, "Brass Lantern");
        // The old rows show until the filter's are read.
        bench.tap(Touch::Filter(StoreFilter::Installed.index(ui::model::StoreSection::Games)));
        open(&mut bench, title);
        assert!(is_panel(&mut bench), "{title} never move to Dusk Ferry");
        assert_eq!(names(&mut bench), named(&[("Dusk Ferry", Standing::Installed)]));
        assert!(marked(&bench).is_empty());
    }
}

#[test]
fn a_page_keeps_its_game_in_another_list() {
    let mut bench = gamed("games-options-kept");
    let not_installed = StoreFilter::NotInstalled.index(ui::model::StoreSection::Games);
    select(&mut bench, "Brass Lantern");
    bench.tap(Touch::Filter(not_installed));
    option(&mut bench, "Details");
    list_behind(&mut bench);
    let Bottom::Pager(page) = bench.screens().1.body else { panic!("not Details") };
    assert_eq!(page.name, "Brass Lantern");
    leave(&mut bench);
    show(&mut bench, StoreFilter::All);
    select(&mut bench, "Brass Lantern");
    bench.tap(Touch::Filter(not_installed));
    bench.press(Key::A);
    list_behind(&mut bench);
    let (top, _) = bench.screens();
    let Top::Store(shown) = top.body else { panic!("not the Store's list") };
    let at = shown.rows.cursor.expect("a cursor");
    assert_eq!((shown.filter, shown.rows.rows[at].name.as_str()), (StoreFilter::NotInstalled, "Brass Lantern"));
    assert_eq!(menu(&mut bench).title, "Brass Lantern");
    bench.press(Key::Down);
    bench.press(Key::A);
    list(&mut bench);
    assert_eq!(marked(&bench), [BRASS]);
}

/// Takes what was read while a page is open.
fn list_behind(bench: &mut Bench) {
    (0..3).for_each(|_| drop(bench.screens()));
}

#[test]
fn options_opened_on_no_row_gain_none() {
    let mut bench = Bench::new("games-options-unread", Some(&unchecked()));
    place(&bench);
    bench.tap(Touch::Tab(Tab::Store));
    bench.press(Key::Select);
    let Top::Store(shown) = bench.screens().0.body else { panic!("not the Store") };
    assert_eq!(shown.check, StoreCheck::Reading);
    bench.press(Key::A);
    let before = menu(&mut bench);
    assert_eq!((before.title.as_str(), before.rows.rows.len()), ("Store", 3), "the list's own acts");
    bench.list_versioned([], Media::Sd);
    settle(&mut bench);
    let Top::Store(shown) = bench.screens().0.body else { panic!("not the Store") };
    assert!(shown.rows.total > 0, "the games came");
    assert_eq!(menu(&mut bench), before);
    bench.press(Key::A);
    assert!(typed_line(&bench).is_some(), "the first row still searches");
}
