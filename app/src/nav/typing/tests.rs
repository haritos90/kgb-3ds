use ui::model::{Bottom, Key, KeyAction, KeyPage, Spot, Tab, Top, Touch};

use crate::nav::Flow;
use crate::nav::files::edit::tests::{keyboard, row_of, type_by_touch};
use crate::nav::music::tests::read_ahead;
use crate::nav::tests::shoulders::together;
use crate::nav::tests::{answer, at_cursor, confirm, files, listed, on, pass_guard, select, typed_line};
use crate::tests::{Bench, wav};
use crate::whole::FsExt;

const NAMES: [&str; 5] = ["alpha.txt", "alps.txt", "beta.txt", "gamma.txt", "delta.txt"];

/// Files on `NAMES`, the search's keys open over it.
fn searching(name: &str) -> Bench {
    let mut bench = files(name, &NAMES);
    select(&mut bench, "gamma.txt");
    together(&mut bench);
    pass_guard(&mut bench);
    bench
}

/// The text typed so far.
fn text(bench: &Bench) -> String {
    typed_line(bench).expect("the keys").1
}

fn tap(bench: &mut Bench, action: KeyAction) -> Flow {
    let row = row_of(&keyboard(bench), action);
    bench.tap(Touch::Row(row))
}

/// The search the list shows.
fn shown(bench: &mut Bench) -> String {
    let Top::Files(list) = bench.screens().0.body else { panic!("not the file list") };
    list.search
}

#[test]
fn the_list_narrows_with_every_key_and_widens_again() {
    let mut bench = searching("typing-live");
    type_by_touch(&mut bench, "al");
    assert_eq!((shown(&mut bench).as_str(), listed(&mut bench).len()), ("al", 2));
    type_by_touch(&mut bench, "ps");
    assert_eq!(listed(&mut bench), ["alps.txt"]);
    bench.press(Key::X);
    bench.press(Key::X);
    assert_eq!((shown(&mut bench).as_str(), listed(&mut bench).len()), ("al", 2), "X takes letters back");
    confirm(&mut bench);
    assert!(matches!(bench.screens().1.body, Bottom::FilePanel(panel) if panel.is_searched));
    assert_eq!((shown(&mut bench).as_str(), at_cursor(&mut bench).as_str()), ("al", "alpha.txt"));
}

#[test]
fn cancel_puts_the_former_search_its_row_and_the_marks_back() {
    let mut bench = files("typing-cancel", &NAMES);
    select(&mut bench, "gamma.txt");
    bench.press(Key::Select);
    let whole = listed(&mut bench);
    together(&mut bench);
    type_by_touch(&mut bench, "alp");
    assert_eq!(listed(&mut bench).len(), 2);
    bench.press(Key::B);
    assert_eq!((shown(&mut bench).as_str(), listed(&mut bench)), ("", whole));
    assert_eq!(at_cursor(&mut bench), "gamma.txt");
    let Top::Files(list) = bench.screens().0.body else { panic!("not the file list") };
    let marked: Vec<&str> = list.rows.rows.iter().filter(|row| row.is_marked).map(|row| row.name.as_str()).collect();
    assert_eq!(marked, ["gamma.txt"], "a mark hidden meanwhile stays");
    // A search that was on comes back too.
    together(&mut bench);
    type_by_touch(&mut bench, "alp");
    confirm(&mut bench);
    bench.press(Key::Down);
    together(&mut bench);
    type_by_touch(&mut bench, "h");
    assert_eq!(listed(&mut bench), ["alpha.txt"]);
    bench.press(Key::B);
    assert_eq!((shown(&mut bench).as_str(), at_cursor(&mut bench).as_str()), ("alp", "alps.txt"));
}

#[test]
fn an_emptied_search_is_no_search_once_done() {
    let mut bench = searching("typing-emptied");
    type_by_touch(&mut bench, "alp");
    let cross = keyboard(&mut bench).spots().iter().position(|spot| *spot == Spot::Clear).expect("the cross");
    bench.tap(Touch::Row(cross));
    assert_eq!((text(&bench).as_str(), listed(&mut bench).len()), ("", NAMES.len() + 1));
    confirm(&mut bench);
    assert!(matches!(bench.screens().1.body, Bottom::FilePanel(panel) if !panel.is_searched));
}

#[test]
fn the_press_that_opened_the_keys_does_not_end_them() {
    let mut bench = files("typing-guard", &NAMES);
    bench.tap(Touch::Search);
    for key in [Key::A, Key::Y, Key::Start] {
        bench.press(key);
        assert!(typed_line(&bench).is_some(), "{key:?} came too soon");
    }
    for key in [Key::A, Key::Y, Key::Start] {
        assert!(matches!(answer(&mut bench, key), Flow::Stay), "{key:?} leaves nothing");
        assert!(typed_line(&bench).is_none(), "{key:?} is Done");
        bench.tap(Touch::Search);
    }
}

#[test]
fn the_buttons_move_the_caret_and_turn_pages_not_tabs() {
    let mut bench = searching("typing-buttons");
    type_by_touch(&mut bench, "aps");
    bench.press(Key::Left);
    bench.press(Key::Left);
    type_by_touch(&mut bench, "l");
    assert_eq!(text(&bench), "alps");
    bench.press(Key::Up);
    bench.press(Key::Select);
    type_by_touch(&mut bench, "x");
    assert_eq!(text(&bench), "Xalps", "Up goes to the start, SELECT gives a capital");
    bench.press(Key::R);
    assert_eq!((keyboard(&mut bench).page, bench.nav.tab), (KeyPage::Digits, Tab::Files));
    let top = bench.screens().0;
    let hints: Vec<&str> = top.hints.iter().map(|hint| hint.label.as_ref()).collect();
    assert_eq!(hints, ["Done", "Cancel", "Pages"]);
    assert!(!top.has_tabs, "L and R turn no tabs now");
}

#[test]
fn the_system_keyboard_takes_the_line_and_gives_it_back() {
    let mut bench = searching("typing-system");
    type_by_touch(&mut bench, "al");
    let Flow::Type(input) = tap(&mut bench, KeyAction::System) else { panic!("no system keyboard") };
    assert_eq!((input.hint, input.initial.as_str()), ("Search", "al"));
    bench.nav.typed(&bench.app, None);
    assert_eq!(text(&bench), "al", "cancelled, it changes nothing");
    tap(&mut bench, KeyAction::System);
    bench.nav.typed(&bench.app, Some("alps".into()));
    assert_eq!((text(&bench).as_str(), listed(&mut bench)), ("alps", vec!["alps.txt".to_string()]));
    tap(&mut bench, KeyAction::System);
    bench.nav.typed(&bench.app, Some(String::new()));
    assert_eq!((text(&bench).as_str(), listed(&mut bench).len()), ("", NAMES.len() + 1), "an empty answer empties it");
}

#[test]
fn music_narrows_as_one_types_and_cancel_goes_back_to_the_song() {
    let mut bench = on("typing-music", Tab::Home);
    bench.app.sd.mkdirs("/music").unwrap();
    for name in ["Amber.wav", "Birch.wav", "Cedar.wav"] {
        bench.app.sd.write_all(&format!("/music/{name}"), &wav()).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    assert_eq!(listed(&mut bench), ["Amber", "Birch", "Cedar"]);
    select(&mut bench, "Cedar");
    together(&mut bench);
    type_by_touch(&mut bench, "bi");
    assert_eq!(listed(&mut bench), ["Birch"]);
    bench.press(Key::B);
    assert_eq!((listed(&mut bench).len(), at_cursor(&mut bench).as_str()), (3, "Cedar"));
}

#[test]
fn titles_narrow_as_one_types_and_come_back_on_cancel() {
    let mut bench = on("typing-titles", Tab::Titles);
    let search = |bench: &mut Bench| {
        let Top::Titles(list) = bench.screens().0.body else { panic!("not the title list") };
        list.search
    };
    together(&mut bench);
    type_by_touch(&mut bench, "qu");
    assert_eq!(search(&mut bench), "qu");
    confirm(&mut bench);
    together(&mut bench);
    type_by_touch(&mut bench, "a");
    assert_eq!(search(&mut bench), "qua");
    bench.press(Key::B);
    assert_eq!(search(&mut bench), "qu");
}

#[test]
fn another_tab_closes_the_keys_and_keeps_the_search() {
    let mut bench = searching("typing-tab");
    type_by_touch(&mut bench, "al");
    bench.nav.enter(Tab::Titles, &mut bench.app);
    assert!(typed_line(&bench).is_none());
    bench.nav.enter(Tab::Files, &mut bench.app);
    assert_eq!((shown(&mut bench).as_str(), listed(&mut bench).len()), ("al", 2));
}
