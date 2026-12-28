//! What a page may type on the keys.

use server::card::dirs::APP;
use server::config::{Folder, Settings};
use server::storage::GAMES_FILE;
use ui::model::controls::files::NEW_FOLDER;

use super::*;
use crate::nav::music::tests::read_ahead;
use crate::nav::tests::{confirm, files, typed_line};
use crate::tests::firmware;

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

/// The screenshot folder's chooser, open in the app's folder.
fn screenshots_chooser(name: &str) -> Bench {
    let mut bench = Bench::new(name, Some(&Settings { screenshot_folder: Folder::parse(APP).unwrap(), ..answered() }));
    bench.tap(Touch::Tab(Tab::System));
    // Settings sits below Updates.
    bench.press(Key::Down);
    bench.press(Key::A);
    let is_folder = |bench: &mut Bench| matches!(bench.screens().0.body, Top::Setting(help) if help.name == language::text(Label::SettingFolder));
    assert!((0..SETTINGS_ROWS).any(|_| {
        bench.press(Key::Down);
        is_folder(&mut bench)
    }));
    bench.press(Key::A);
    bench
}

/// The music folder's chooser, open in the app's folder.
fn music_chooser(name: &str) -> Bench {
    let mut bench = Bench::new(name, Some(&Settings { music_folder: Folder::parse(APP).unwrap(), ..answered() }));
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &firmware()).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench
}

#[test]
fn a_page_makes_no_folder_where_the_app_keeps_a_file_in_any_chooser() {
    let kept = server::paths::name(GAMES_FILE);
    for (chooser, open) in
        [("screenshots", screenshots_chooser as fn(&str) -> Bench), ("music", music_chooser as fn(&str) -> Bench)]
    {
        for (source, name, is_made) in
            [(Source::Page, kept, false), (Source::Page, "shots", true), (Source::Console, kept, true)]
        {
            let mut bench = open(&format!("page-{chooser}-{source:?}-{name}"));
            let Top::Files(list) = bench.screens().0.body else { panic!("{chooser}: not the chooser") };
            assert_eq!(list.crumbs.last().map(String::as_str), Some(server::paths::name(APP)), "{chooser}");
            bench.press(NEW_FOLDER.key);
            let (start, last) = name.split_at(name.len() - 1);
            bench.nav.typed(Some(start.into()));
            let letter = row_of(&keyboard(&mut bench), KeyAction::Char(last.chars().next().unwrap()));
            tapped_from_page(&mut bench, Touch::Row(letter));
            pass_guard(&mut bench);
            if source == Source::Page {
                from_page(&mut bench, Key::Y);
            } else {
                bench.press(Key::Y);
            }
            bench.fake.workers.settle();
            assert_eq!(refused(&bench), !is_made, "{chooser}: {source:?}, {name}");
            assert_eq!(bench.app.sd.stat(&server::paths::join(APP, name)).is_ok(), is_made, "{chooser}: {name}");
        }
    }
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
