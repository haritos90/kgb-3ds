//! Pages of a row that leaves the list.

use server::platform::Media;
use ui::Label;
use ui::model::{Key, Tab, Touch};

use super::{FRAMES, on_programs, settled};
use crate::language;
use crate::nav::tests::on;
use crate::nav::titles::launch::tests::menu;
use crate::nav::titles::page::{Origin, Page};
use crate::platform::Platform;
use crate::tests::Bench;

const TITLES: [u64; 2] = [0x0004_0000_0003_0100, 0x0004_0000_0003_0200];
const FILES: [&str; 2] = ["/3ds/Alpha.3dsx", "/3ds/Beta.3dsx"];

/// Alpha selected, then deleted as `open` leaves its page.
fn deleted_under(test: &str, open: &[Key]) -> Bench {
    let mut bench = on_programs(test, &FILES, "Alpha.3dsx");
    for key in open {
        bench.press(*key);
    }
    assert!(bench.nav.titles.page != Page::Panel);
    bench.app.sd.remove_file(FILES[0]).unwrap();
    bench.nav.titles.reload_homebrew();
    bench
}

/// Frames enough to read the files again and take them.
fn relisted(bench: &mut Bench) {
    for _ in 0..FRAMES {
        bench.screens();
    }
}

#[test]
fn a_titles_menu_closes_with_it_and_the_key_that_meets_it_does_nothing() {
    let mut bench = on("gone-title", Tab::Home);
    bench.list_titles(TITLES, Media::Sd);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.press(Key::A);
    let uninstall = (language::string(Label::TitleUninstall), true);
    let row = menu(&mut bench).iter().position(|row| *row == uninstall).unwrap();
    let gone = bench.nav.titles.current().unwrap().id;
    bench.fake.listing().forget();
    bench.list_titles(TITLES.into_iter().filter(|id| *id != gone), Media::Sd);
    bench.tap(Touch::Row(row));
    assert!(bench.nav.ask.is_none(), "nothing is asked about its neighbour");
    assert!(bench.nav.titles.page == Page::Panel);
}

#[test]
fn a_programs_menu_closes_with_it() {
    let mut bench = deleted_under("gone-menu", &[Key::A]);
    relisted(&mut bench);
    assert!(bench.nav.titles.page == Page::Panel);
}

#[test]
fn properties_close_with_their_row() {
    let mut bench = deleted_under("gone-properties", &[Key::X]);
    relisted(&mut bench);
    assert!(bench.nav.titles.page == Page::Panel);
}

#[test]
fn view_opened_from_a_menu_goes_back_to_the_card_once_the_row_is_gone() {
    let mut bench = deleted_under("gone-view", &[Key::A]);
    bench.nav.titles.open_view(Origin::Menu);
    settled(&mut bench);
    assert!(matches!(bench.nav.titles.page, Page::View { from: Origin::Panel, .. }));
}

#[test]
fn a_menu_stays_open_while_another_row_goes() {
    let mut bench = on_programs("gone-other", &FILES, "Beta.3dsx");
    bench.press(Key::A);
    bench.app.sd.remove_file(FILES[0]).unwrap();
    bench.nav.titles.reload_homebrew();
    let names = settled(&mut bench);
    assert!(!names.iter().any(|name| name == "Alpha.3dsx"), "{names:?}");
    assert!(bench.nav.titles.page == Page::Menu);
}
