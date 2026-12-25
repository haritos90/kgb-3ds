//! Each question a run asks, answered yes and no.

use std::sync::atomic::{AtomicBool, Ordering};

use server::platform::{Media, Title, Titles};
use server::store::follow::Phase;
use ui::screens::Point;

use super::removals::paused;
use super::*;
use crate::nav::store::orders::Wanted;
use crate::nav::tests::pass_guard;
use crate::nav::tests::presses::{Hands, spot};
use crate::tests::wait_until;

/// A run that asks as `steps` say, once let go.
fn about_to_ask(test: &str, steps: &[String]) -> (Bench, Arc<AtomicBool>) {
    let mut bench = placed(test, &[with_steps(steps)], &[("theme.zip", b"theme")]);
    let (site, go) = paused(b"new");
    bench.fake.host.sites.serve(&format!("{WEB}/lantern.3dsx"), site);
    run(&mut bench, "Install");
    bench.screens();
    (bench, go)
}

/// Lets the run come to its question, still unseen.
fn go_on(bench: &Bench, go: &AtomicBool) {
    go.store(true, Ordering::Release);
    let is_asking = || bench.app.store_runs().iter().any(|run| matches!(run.look().phase, Phase::Asking(_)));
    wait_until(is_asking, "the question");
}

#[test]
fn a_button_down_before_a_question_loses_nothing_for_good() {
    let notes = "/3ds/notes.txt";
    let (mut bench, go) = about_to_ask("store-held-button", &[step("deleteFile", &["file", notes])]);
    bench.app.sd.write_all(notes, b"mine").unwrap();
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    go_on(&bench, &go);
    let mut hands = Hands::default();
    hands.hold(&mut bench, Key::Y);
    assert_eq!(asked(&mut bench).expect("the question").title, "The store asks");
    pass_guard(&mut bench);
    hands.lift(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some(), "the lift answered");
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, notes).as_deref(), Some(&b"mine"[..]));
}

#[test]
fn a_finger_down_before_a_question_answers_nothing() {
    let ask = step("promptMessage", &["message", "Add the theme too?", "count", "1"]);
    let (mut bench, go) = about_to_ask("store-held-finger", &[ask, download("theme.zip", "/theme.zip")]);
    let mut hands = Hands::default();
    hands.touch(&mut bench, None);
    let before = spot(&bench.screens().1, Key::Y);
    let (x, y) = (270, 166);
    hands.touch(&mut bench, Some(Point { x, y }));
    go_on(&bench, &go);
    hands.touch(&mut bench, Some(Point { x, y }));
    assert!(asked(&mut bench).is_some());
    let after = spot(&bench.screens().1, Key::Y);
    assert!([before, after].iter().all(|spots| spots.contains(&(x, y))), "a spot that acts as Y on both");
    pass_guard(&mut bench);
    hands.touch(&mut bench, None);
    assert!(asked(&mut bench).is_some(), "the lift answered");
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, "/theme.zip"), None);
}

#[test]
fn a_package_asks_over_a_title_that_its_sheet_did_not_tell_of() {
    const STRANGE: u64 = ANVIL + 0x100;
    let cases = [
        ("strange", STRANGE, "Anvil", 0, "", true),
        ("listed", ANVIL, "Anvil", 0, "", false),
        ("listed-other", ANVIL, "Lantern Bay", 0, "", true),
        ("newer", ANVIL, "Anvil", u16::MAX, "", true),
        ("newer-told", ANVIL, "Anvil", u16::MAX, "9.0.0", false),
    ];
    for (test, title, name, version, installed, is_asked) in cases {
        let mut anvil_package = package();
        anvil_package[TITLE_ID_AT..][..8].copy_from_slice(&title.to_be_bytes());
        let mut bench = placed(&format!("store-title-{test}"), &[anvil()], &[("anvil.cia", &anvil_package)]);
        let there = Title { id: title, media: Some(Media::Sd), version, name: name.into(), ..Title::default() };
        bench.fake.host.add_title(there);
        let shown = wanted(bench.nav.store.homebrew.app(0).unwrap(), Running::of(&bench.app));
        let shown = Wanted { standing: server::store::Standing::Ahead, installed: installed.into(), ..shown };
        let sheet = bench.nav.store.work.sheet(Kind::Run(Run::new(shown, None)));
        bench.nav.open(Ask::Store(sheet));
        assert_eq!(prompt(&mut bench).name.contains('→'), !installed.is_empty(), "{test}");
        answer(&mut bench, Key::Y);
        if is_asked {
            let sheet = question(&mut bench);
            assert_eq!((sheet.title.as_str(), sheet.is_dangerous), ("The store asks", true), "{test}");
            let told = lines(&sheet);
            assert!(told[0].contains(name) && told.contains(&"Undo cannot keep it: no way back"), "{told:?}");
            answer(&mut bench, Key::B);
        }
        finish(&mut bench);
        let is_left = bench.fake.host.installed_version(title, Media::Sd) == Some(version);
        assert_eq!((is_left, asked(&mut bench)), (is_asked, None), "{test}");
    }
}

/// A foreign file where Lantern goes, and no undo.
fn foreign(test: &str) -> Bench {
    let settings = Settings { undo_space: no_undo(), ..unchecked() };
    let mut bench = placed_on(test, &[lantern("")], &[("lantern.3dsx", b"new")], &settings);
    bench.app.sd.mkdirs("/3ds/lantern").unwrap();
    bench.app.sd.write_all(LANTERN, b"mine").unwrap();
    bench.press(Key::A);
    let label = pairs(&menu(&mut bench))[1].0.to_string();
    bench.press(Key::B);
    run(&mut bench, &label);
    bench
}

#[test]
fn a_foreign_file_past_undo_is_asked_about_and_yes_replaces_it() {
    let mut bench = foreign("store-lost-yes");
    let asked_now = question(&mut bench);
    assert_eq!((asked_now.title.as_str(), asked_now.name.as_str()), ("Continue without undo?", "Lantern Sync"));
    assert_eq!(asked_now.lines[0].text, "lantern.3dsx");
    assert!(asked_now.is_dangerous);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"mine"[..]));
    bench.press(Key::Y);
    bench.press(Key::B);
    assert!(asked(&mut bench).is_some(), "keys held for something else answer nothing");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"new"[..]));
}

#[test]
fn a_foreign_file_past_undo_stays_when_the_answer_is_no() {
    let mut bench = foreign("store-lost-no");
    question(&mut bench);
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"mine"[..]));
    let ended = bench.app.state.finished_installs();
    assert_eq!(ended.len(), 1);
    assert!(!ended[0].is_ok());
}

#[test]
fn a_start_up_file_an_archive_brings_is_asked_about_by_name() {
    for (is_yes, test) in [(true, "store-guarded-yes"), (false, "store-guarded-no")] {
        let unpack = step("extractFile", &["file", "/lantern.zip", "input", "", "output", "/"]);
        let app = with_steps(&[download("lantern.zip", "/lantern.zip"), unpack]);
        let pack = zip("boot.3dsx", b"menu");
        let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new"), ("lantern.zip", &pack)]);
        run(&mut bench, "Install");
        let asked_now = question(&mut bench);
        assert_eq!((asked_now.title.as_str(), lines(&asked_now)[0]), ("Change start-up files?", "boot.3dsx"));
        assert_eq!(value(&page(&mut bench), "Start-up file"), Some("/boot.3dsx"));
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        finish(&mut bench);
        assert_eq!(on_card(&bench, "/boot.3dsx").is_some(), is_yes);
    }
}

#[test]
fn a_system_file_among_start_up_files_names_the_question_and_each_kind() {
    let unpack = |name: &str| step("extractFile", &["file", name, "input", "", "output", "/"]);
    let (menu, system) = (zip("boot.3dsx", b"menu"), zip("luma/config.ini", b"set"));
    let both = [download("a.zip", "/a.zip"), unpack("/a.zip"), download("b.zip", "/b.zip"), unpack("/b.zip")];
    let bodies: [(&str, &[u8]); 3] = [("lantern.3dsx", b"new"), ("a.zip", &menu), ("b.zip", &system)];
    let mut bench = placed("store-guarded-both", &[with_steps(&both)], &bodies);
    run(&mut bench, "Install");
    let first = question(&mut bench);
    assert_eq!((first.title.as_str(), lines(&first)[0]), ("Change start-up files?", "boot.3dsx"));
    answer(&mut bench, Key::Y);
    let second = question(&mut bench);
    assert_eq!((second.title.as_str(), lines(&second)[0]), ("Change system files?", "config.ini"));
    assert_eq!(value(&page(&mut bench), "System file"), Some("/luma/config.ini"));
    answer(&mut bench, Key::B);
    finish(&mut bench);
}

#[test]
fn a_folder_with_files_is_asked_about_and_no_keeps_it() {
    for (is_yes, test) in [(true, "store-folder-yes"), (false, "store-folder-no")] {
        let app = with_steps(&[step("rmdir", &["directory", "/3ds/old-lantern/"])]);
        let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new")]);
        bench.app.sd.mkdirs("/3ds/old-lantern").unwrap();
        bench.app.sd.write_all("/3ds/old-lantern/notes.txt", b"mine").unwrap();
        run(&mut bench, "Install");
        let asked_now = question(&mut bench);
        assert_eq!((asked_now.title.as_str(), lines(&asked_now)[0]), ("Delete?", "old-lantern"));
        assert!(lines(&asked_now)[1].contains("with its contents"));
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        finish(&mut bench);
        assert_eq!(on_card(&bench, "/3ds/old-lantern/notes.txt").is_none(), is_yes);
        assert!(on_card(&bench, LANTERN).is_some(), "the run went on");
    }
}

#[test]
fn a_stores_own_question_shows_its_words_and_the_answer_chooses_the_steps() {
    for (is_yes, test) in [(true, "store-words-yes"), (false, "store-words-no")] {
        let ask = step("promptMessage", &["message", "Add the theme too?\\nIt is large.", "count", "1"]);
        let app = with_steps(&[ask, download("theme.zip", "/lantern-theme.zip")]);
        let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new"), ("theme.zip", b"theme")]);
        run(&mut bench, "Install");
        bench.tap(Touch::Tab(Tab::Home));
        let asked_now = question(&mut bench);
        assert_eq!(asked_now.title, "The store asks", "on any tab");
        assert_eq!(lines(&asked_now), ["Add the theme too?", "It is large."]);
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        finish(&mut bench);
        assert_eq!(on_card(&bench, "/lantern-theme.zip").is_some(), is_yes);
        assert!(on_card(&bench, LANTERN).is_some());
    }
}

#[test]
fn a_long_question_says_that_it_goes_on_above() {
    let text = (1..12).map(|at| format!("Line {at} of the words.")).collect::<Vec<_>>().join("\\n");
    let ask = step("promptMessage", &["message", &format!("{text}\\nDelete your saves?"), "count", "0"]);
    let mut bench = placed("store-long-question", &[with_steps(&[ask])], &[("lantern.3dsx", b"new")]);
    run(&mut bench, "Install");
    let sheet = question(&mut bench);
    assert_eq!(lines(&sheet).last(), Some(&"More on the top screen"));
    assert!(every_fact(&mut bench).iter().any(|(_, value)| value == "Delete your saves?"));
    answer(&mut bench, Key::B);
    finish(&mut bench);
}
