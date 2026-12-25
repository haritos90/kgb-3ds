//! What a watching page may confirm and answer.

use server::store::follow::Phase;

use super::*;
use crate::nav::tests::pass_guard;

/// A page's press of `key`.
fn press_from_page(bench: &mut Bench, key: Key) {
    let bit = Buttons::from(key);
    bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
}

#[test]
fn a_page_moves_the_consoles_y_to_no_other_script() {
    let more = script("other", &[download("other", "/3ds/other.3dsx")]);
    let mut bench = placed("store-page-row", &[lantern(&more)], &[("lantern.3dsx", b"new"), ("other", b"other")]);
    option(&mut bench, "Install");
    prompt(&mut bench);
    pass_guard(&mut bench);
    press_from_page(&mut bench, Key::Down);
    // The person still sees the first row chosen.
    bench.press(Key::Y);
    assert_eq!(prompt(&mut bench).cursor, 1);
    assert!(bench.app.store_runs().is_empty());
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert!(on_card(&bench, "/3ds/other.3dsx").is_some(), "Y answers once the row was seen");
}

const NOTES: &str = "/3ds/notes.txt";

/// `app`'s install sheet over a person's own files at `paths`.
fn over_files(test: &str, app: Made, paths: &[&str]) -> Bench {
    let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new"), ("menu.3dsx", b"menu")]);
    for path in paths {
        bench.app.sd.mkdirs(server::paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, b"mine").unwrap();
    }
    option(&mut bench, "Install");
    prompt(&mut bench);
    bench
}

#[test]
fn a_page_confirms_no_run_that_takes_a_persons_file() {
    let deletes = with_steps(&[step("deleteFile", &["file", NOTES])]);
    let moves = with_steps(&[step("move", &["old", LANTERN, "new", NOTES])]);
    let cases = [
        ("store-page-deletes", deletes, NOTES),
        ("store-page-moves", moves, NOTES),
        ("store-page-covers", lantern(""), LANTERN),
    ];
    for (test, app, path) in cases {
        let mut bench = over_files(test, app, &[path]);
        answer_from_page(&mut bench, Key::Y);
        assert!(asked(&mut bench).is_some() && bench.app.store_runs().is_empty(), "{test}");
        answer(&mut bench, Key::Y);
        assert_eq!(asked(&mut bench), None, "{test}: the console may");
        finish(&mut bench);
    }
}

#[test]
fn a_page_updates_the_apps_own_files() {
    let mut bench = placed("store-page-update", &[lantern("")], &[("lantern.3dsx", b"one")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    publish(&mut bench);
    option(&mut bench, "Update");
    prompt(&mut bench);
    answer_from_page(&mut bench, Key::Y);
    assert_eq!(asked(&mut bench), None);
    finish(&mut bench);
    assert_eq!(bench.app.state.finished_installs().len(), 2);
}

/// A run asks before `more`; a page says Yes.
fn answered_by_page(test: &str, more: &[String], file: &str) -> (Bench, bool) {
    let ask = step("promptMessage", &["message", "Install the menu too?", "count", "1"]);
    let mut bench = over_files(test, with_steps(&[&[ask], more].concat()), &[file]);
    answer(&mut bench, Key::Y);
    question(&mut bench);
    answer_from_page(&mut bench, Key::Y);
    let is_open = asked(&mut bench).is_some();
    (bench, is_open)
}

#[test]
fn a_page_answers_no_question_of_a_run_that_reaches_further() {
    let start = [download("menu.3dsx", "/boot.3dsx")];
    let other = [step("deleteFile", &["file", NOTES])];
    for (test, more, file) in [("store-page-asks-start", start, "/boot.3dsx"), ("store-page-asks-other", other, NOTES)]
    {
        let (mut bench, is_open) = answered_by_page(test, &more, file);
        assert!(is_open, "{test}");
        // B is No there, not only a way back.
        let number = |bench: &Bench| match bench.app.store_runs()[0].look().phase {
            Phase::Asking(question) => question.number,
            phase => panic!("{test}: {phase:?}"),
        };
        let open = number(&bench);
        answer_from_page(&mut bench, Key::B);
        assert!(asked(&mut bench).is_some() && number(&bench) == open, "{test}");
        answer(&mut bench, Key::B);
        finish(&mut bench);
        assert_eq!(on_card(&bench, file).as_deref(), Some(&b"mine"[..]), "{test}");
    }
}

#[test]
fn a_page_answers_a_question_of_a_plain_run() {
    let own = [download("menu.3dsx", "/3ds/lantern/menu.3dsx")];
    let (mut bench, is_open) = answered_by_page("store-page-asks-own", &own, NOTES);
    assert!(!is_open);
    finish(&mut bench);
    assert!(on_card(&bench, "/3ds/lantern/menu.3dsx").is_some());
}
