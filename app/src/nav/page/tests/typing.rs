//! What a page may type on the keys.

use super::*;
use crate::nav::tests::{confirm, files, typed_line};

#[test]
fn a_page_types_a_search_but_never_opens_the_system_keyboard() {
    let mut bench = on("page-search", Tab::Files);
    tapped_from_page(&mut bench, Touch::Search);
    let globe = Touch::Row(row_of(&keyboard(&mut bench), KeyAction::System));
    assert!(matches!(tapped_from_page(&mut bench, globe), Flow::Stay) && refused(&bench));
    assert!(typed_line(&bench).is_some(), "the keys stay open");
    assert!(matches!(bench.tap(globe), Flow::Type(_)), "the console may");
}

#[test]
fn a_page_renames_a_file_on_the_keys() {
    let mut bench = files("page-rename", &["quarry.cia"]);
    choose(&mut bench, "quarry.cia", Action::Rename);
    let letter = Touch::Row(row_of(&keyboard(&mut bench), KeyAction::Char('s')));
    tapped_from_page(&mut bench, letter);
    pass_guard(&mut bench);
    from_page(&mut bench, Key::Y);
    assert!(!refused(&bench) && typed_line(&bench).is_none());
    assert!(bench.app.sd.stat("/quarrys.cia").is_ok());
}

#[test]
fn links_are_typed_at_the_console_alone_and_shown_to_no_page() {
    for ask in [|| Ask::LinkFrom { last: None }, || Ask::AddStore(Adding::From)] {
        let mut bench = on("page-link", Tab::Home);
        asked(&mut bench, ask());
        assert!(matches!(from_page(&mut bench, link::TYPE), Flow::Stay) && refused(&bench));
        assert!(bench.nav.ask.is_some() && typed_line(&bench).is_none(), "the chooser stays open");
        confirm(&mut bench);
        assert_eq!(typed_line(&bench).map(|(hint, _)| hint), Some("Link"), "the console may");
        assert_eq!(bench.nav.console_only(), ConsoleOnly::Typing);
        let (top, bottom) = bench.screens();
        assert_eq!(bench.nav.withheld(&top, &bottom), Withheld { top: false, bottom: true });
        for key in [Key::B, Key::X, Key::Y] {
            assert!(matches!(from_page(&mut bench, key), Flow::Stay) && refused(&bench), "{key:?}");
        }
        assert!(typed_line(&bench).is_some_and(|(_, text)| text == "https://"), "untouched");
        bench.press(Key::B);
        assert_eq!(bench.nav.console_only(), ConsoleOnly::None);
    }
}
