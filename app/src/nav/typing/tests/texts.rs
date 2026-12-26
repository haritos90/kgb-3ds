//! Names, folders and links typed on the keys.

use server::install::link::MOST_LINK_BYTES;
use server::paths::MAX_NAME_UNITS;
use server::state::{Job, JobEnd, Kind, Reach, Subject, Versions};
use ui::model::{Bottom, CONFIRM_KEY, Key, KeyAction, Tab, Touch};

use super::tap;
use crate::nav::confirm::Ask;
use crate::nav::files::actions::Action;
use crate::nav::files::edit::tests::type_by_touch;
use crate::nav::tests::{answer, choose, confirm, enter_text, files, listed, on, typed_line};
use crate::nav::{Flow, link};
use crate::tests::Bench;
use crate::whole::FsExt;

/// The open line: hint, text and the most it takes.
fn line(bench: &mut Bench) -> (&'static str, String, usize) {
    let Bottom::Keyboard(board) = bench.screens().1.body else { panic!("not the keys") };
    let line = board.line.expect("one line");
    (line.hint, line.text, line.most)
}

#[test]
fn each_text_keeps_its_hint_its_first_text_and_its_limit() {
    let mut bench = files("texts-limits", &["a.txt"]);
    let check = |bench: &mut Bench, hint: &'static str, first: &str, most: usize| {
        assert_eq!(line(bench), (hint, first.to_string(), most));
        bench.press(Key::B);
        assert!(typed_line(bench).is_none(), "{hint}: B closes the keys");
    };
    choose(&mut bench, "a.txt", Action::Rename);
    check(&mut bench, "Name", "a.txt", MAX_NAME_UNITS);
    choose(&mut bench, "a.txt", Action::New);
    confirm(&mut bench);
    check(&mut bench, "Folder name", "", MAX_NAME_UNITS);
    choose(&mut bench, "a.txt", Action::New);
    answer(&mut bench, Key::X);
    check(&mut bench, "File name", "", MAX_NAME_UNITS);
    choose(&mut bench, "a.txt", Action::GoTo);
    check(&mut bench, "Folder path", "/", 1024);
    bench.nav.open(Ask::LinkFrom { last: None });
    answer(&mut bench, link::TYPE);
    check(&mut bench, "Link", "https://", MOST_LINK_BYTES);
}

#[test]
fn a_file_is_renamed_by_touch_before_its_extension() {
    let mut bench = files("texts-rename", &["quarry.cia"]);
    assert!(matches!(choose(&mut bench, "quarry.cia", Action::Rename), Flow::Stay), "no system keyboard");
    type_by_touch(&mut bench, "s");
    assert_eq!(typed_line(&bench), Some(("Name", "quarrys.cia".to_string())));
    confirm(&mut bench);
    assert!(typed_line(&bench).is_none(), "Done closes the keys");
    assert_eq!(bench.app.sd.read_all("/quarrys.cia").unwrap(), b"data");
    assert!(bench.app.sd.stat("/quarry.cia").is_err());
}

#[test]
fn a_cancelled_and_a_blank_name_change_nothing() {
    let mut bench = files("texts-nothing", &["quarry.cia"]);
    let before = listed(&mut bench);
    choose(&mut bench, "quarry.cia", Action::Rename);
    type_by_touch(&mut bench, "s");
    bench.press(Key::B);
    assert_eq!(listed(&mut bench), before, "cancelled");
    choose(&mut bench, "quarry.cia", Action::New);
    confirm(&mut bench);
    tap(&mut bench, KeyAction::Space);
    confirm(&mut bench);
    assert!(typed_line(&bench).is_none() && bench.toast().is_none());
    assert_eq!(listed(&mut bench), before, "blank");
}

#[test]
fn a_name_the_card_refuses_stays_on_the_keys_and_is_told_what_is_wrong() {
    let mut bench = files("texts-refused", &["quarry.cia"]);
    let before = listed(&mut bench);
    let (dot, refused) = ("Names cannot end with a dot", "Names cannot contain ");
    for (typed, message) in [
        ("..", dot.to_string()),
        (".", dot.to_string()),
        ("notes.", dot.to_string()),
        ("../up", format!("{refused}/")),
        ("box/notes", format!("{refused}/")),
        ("box\\notes", format!("{refused}\\")),
        ("a?b", format!("{refused}?")),
    ] {
        for (action, key) in [(Action::Rename, None), (Action::New, Some(CONFIRM_KEY)), (Action::New, Some(Key::X))] {
            choose(&mut bench, "quarry.cia", action);
            if let Some(key) = key {
                answer(&mut bench, key);
            }
            enter_text(&mut bench, typed);
            assert_eq!(bench.toast(), Some(message.clone()), "{typed}");
            assert_eq!(typed_line(&bench).map(|(_, text)| text).as_deref(), Some(typed), "the keys stay");
            bench.press(Key::B);
            assert!(typed_line(&bench).is_none() && bench.toast().is_none());
            assert_eq!(listed(&mut bench), before, "{typed}");
        }
    }
}

#[test]
fn a_refused_name_is_put_right_on_the_same_keys() {
    let mut bench = files("texts-put-right", &["quarry.cia"]);
    choose(&mut bench, "quarry.cia", Action::Rename);
    type_by_touch(&mut bench, "s");
    enter_text(&mut bench, "quarrys.cia.");
    assert_eq!(bench.toast().as_deref(), Some("Names cannot end with a dot"));
    tap(&mut bench, KeyAction::Backspace);
    confirm(&mut bench);
    assert!(typed_line(&bench).is_none() && bench.toast().is_none());
    assert!(bench.app.sd.stat("/quarrys.cia").is_ok() && bench.app.sd.stat("/quarry.cia").is_err());
}

#[test]
fn a_typed_link_is_asked_about_on_the_first_tab() {
    let mut bench = on("texts-link", Tab::Home);
    bench.press(Key::Y);
    answer(&mut bench, link::TYPE);
    type_by_touch(&mut bench, "files.example/a.cia");
    confirm(&mut bench);
    assert!(matches!(&bench.nav.ask, Some(Ask::InstallLinks { links }) if links == &["https://files.example/a.cia"]));
    // The next text is no link.
    bench.press(Key::B);
    bench.tap(Touch::Tab(Tab::Files));
    assert!(!bench.nav.types_link());
}

#[test]
fn another_tab_drops_a_name_half_typed() {
    let mut bench = files("texts-tab", &["quarry.cia"]);
    choose(&mut bench, "quarry.cia", Action::Rename);
    type_by_touch(&mut bench, "s");
    bench.nav.enter(Tab::Home, &mut bench.app);
    assert!(typed_line(&bench).is_none());
    assert!(bench.app.sd.stat("/quarry.cia").is_ok(), "nothing renamed");
}

#[test]
fn the_system_keyboard_waits_for_all_writing_work_and_says_so() {
    let mut bench = files("texts-working", &["quarry.cia"]);
    choose(&mut bench, "quarry.cia", Action::Rename);
    let install = bench.app.state.begin_install(None, "a.cia", 1, Versions::default());
    let copy = bench.app.state.begin(Job::new(Kind::Copy, Subject::Items(3)), 10, Reach::Anywhere);
    for work in [install, copy] {
        assert!(matches!(tap(&mut bench, KeyAction::System), Flow::Stay));
        assert_eq!(bench.toast().as_deref(), Some("System keyboard waits for work to end"));
        work.end(JobEnd::Done);
    }
    type_by_touch(&mut bench, "s");
    assert_eq!(typed_line(&bench).map(|(_, text)| text).as_deref(), Some("quarrys.cia"), "the own keys go on");
    let Flow::Type(input) = tap(&mut bench, KeyAction::System) else { panic!("no system keyboard") };
    assert_eq!((input.hint, input.initial.as_str()), ("Name", "quarrys.cia"));
    assert!(bench.toast().is_none());
    // Its text goes with it, however it was left.
    assert!(bench.app.state.open_keyboard().is_none(), "it holds work back while it is open");
    drop(input);
    assert!(bench.app.state.open_keyboard().is_some());
}

#[test]
fn the_system_keyboard_types_no_more_than_the_line_takes() {
    let mut bench = files("texts-system-limit", &["quarry.cia"]);
    choose(&mut bench, "quarry.cia", Action::Rename);
    let Flow::Type(input) = tap(&mut bench, KeyAction::System) else { panic!("no system keyboard") };
    assert_eq!(input.limit() as usize, MAX_NAME_UNITS);
    bench.nav.typed(Some("\u{1F600}".repeat(MAX_NAME_UNITS)));
    assert_eq!(line(&mut bench).1, "\u{1F600}".repeat(MAX_NAME_UNITS / 2), "no half of a character");
}
