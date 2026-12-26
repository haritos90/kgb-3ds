//! Each question a run asks, answered yes and no.

use std::sync::atomic::{AtomicBool, Ordering};

use server::platform::{Media, Title, Titles};
use server::store::follow::Phase;
use server::titles::found::Proof;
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
    assert_eq!(asked(&mut bench).expect("the question").title, "Change files?");
    pass_guard(&mut bench);
    hands.lift(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some(), "the lift answered");
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, notes).as_deref(), Some(&b"mine"[..]));
}

#[test]
fn a_finger_down_before_a_question_answers_nothing() {
    let notes = "/3ds/notes.txt";
    let (mut bench, go) = about_to_ask("store-held-finger", &[step("deleteFile", &["file", notes])]);
    bench.app.sd.write_all(notes, b"mine").unwrap();
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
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
    assert_eq!(on_card(&bench, notes).as_deref(), Some(&b"mine"[..]));
}

#[test]
fn a_package_asks_over_a_title_that_its_sheet_did_not_tell_of() {
    const STRANGE: u64 = ANVIL + 0x100;
    let cases = [
        ("strange", STRANGE, "Anvil", 0, "", true),
        ("unseen", ANVIL, "Anvil", 0, "", true),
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
        let proofs = if ["strange", "unseen"].contains(&test) { Vec::new() } else { vec![Proof::Title(title)] };
        let shown = Wanted { standing: server::store::Standing::Ahead, installed: installed.into(), proofs, ..shown };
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

/// A question of the store's, whose Yes adds `file`.
fn asking_for(words: &str, file: &str) -> [String; 2] {
    [step("promptMessage", &["message", words, "count", "1"]), download("theme.zip", file)]
}

/// Whether nothing was downloaded and no run began.
fn is_untouched(bench: &Bench) -> bool {
    bench.app.store_runs().is_empty() && bench.app.state.transfer_count() == 0
}

#[test]
fn a_stores_questions_come_one_by_one_before_the_run_and_choose_its_steps() {
    let words = ["Add the theme too?\\nIt is large.", "Add music?"];
    let (theme, music) = ("/lantern-theme.zip", "/lantern-music.zip");
    let steps = [asking_for(words[0], theme), asking_for(words[1], music)].concat();
    for (answers, test) in [([true, false], "store-words-one"), ([false, true], "store-words-other")] {
        let mut bench = placed(test, &[with_steps(&steps)], &[("lantern.3dsx", b"new"), ("theme.zip", b"theme")]);
        run(&mut bench, "Install");
        for (at, told) in [&["Add the theme too?", "It is large."][..], &["Add music?"]].into_iter().enumerate() {
            let sheet = prompt(&mut bench);
            assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("The store asks", "Lantern Sync 1.2.0"));
            assert_eq!((lines(&sheet), is_untouched(&bench)), (told.to_vec(), true));
            assert!(every_fact(&mut bench).iter().any(|(_, value)| value == told[0]));
            let key = if answers[at] { Key::Y } else { Key::B };
            bench.press(key);
            assert_eq!(lines(&prompt(&mut bench)), told, "the press that opened it answers nothing");
            answer(&mut bench, key);
        }
        assert_eq!(asked(&mut bench), None);
        finish(&mut bench);
        let is_here = [theme, music, LANTERN].map(|file| on_card(&bench, file).is_some());
        assert_eq!((is_here, bench.app.store_runs().len()), ([answers[0], answers[1], true], 1), "{test}");
    }
}

#[test]
fn an_add_on_that_asks_the_same_words_keeps_an_answer_of_its_own() {
    let words = "Extract the folder?";
    let (main, extra) = ("/lantern-main.zip", "/lantern-extra.zip");
    let add_on = script("[Add-on] Themes", &asking_for(words, extra));
    for (answers, test) in [([false, true], "store-same-words-extra"), ([true, false], "store-same-words-main")] {
        let app = with_steps(&asking_for(words, main));
        let app = Made { details: format!("{}{add_on}", app.details), ..app };
        let mut bench = placed(test, &[app], &[("lantern.3dsx", b"new"), ("theme.zip", b"theme")]);
        option(&mut bench, "Install");
        prompt(&mut bench);
        bench.tap(Touch::Row(1));
        prompt(&mut bench);
        answer(&mut bench, Key::Y);
        for (is_yes, about) in answers.into_iter().zip(["lantern.3dsx", "[Add-on] Themes"]) {
            let sheet = prompt(&mut bench);
            assert_eq!((lines(&sheet), sheet.name.as_str()), (vec![words], about), "{test}");
            answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        }
        finish(&mut bench);
        let is_here = [main, extra, LANTERN].map(|file| on_card(&bench, file).is_some());
        assert_eq!((asked(&mut bench), is_here), (None, [answers[0], answers[1], true]), "{test}");
    }
}

#[test]
fn answers_that_leave_nothing_to_do_say_so() {
    let steps = asking_for("Add music?", "/lantern-music.zip");
    let app = Made { details: script("lantern.3dsx", &steps), ..lantern("") };
    let mut bench = placed("store-words-nothing", &[app], &[("theme.zip", b"theme")]);
    run(&mut bench, "Install");
    prompt(&mut bench);
    answer(&mut bench, Key::B);
    assert_eq!((asked(&mut bench), is_untouched(&bench)), (None, true));
    assert_eq!(bench.toast().as_deref(), Some("Nothing left to install"));
}

#[test]
fn a_no_takes_back_what_the_sheet_told_of_its_steps() {
    let mine = "/3ds/lantern/settings.ini";
    let steps = [
        step("promptMessage", &["message", "Delete the old settings?", "count", "1"]),
        step("deleteFile", &["file", mine]),
        download("theme.zip", "/theme.zip"),
        step("extractFile", &["file", "/theme.zip", "input", "^", "output", "/3ds/lantern/"]),
        step("deleteFile", &["file", "/theme.zip"]),
    ];
    let archive = zip_of(&[("settings.ini", b"new")]);
    for is_yes in [true, false] {
        let app = Made { details: script("lantern.3dsx", &steps), ..lantern("") };
        let mut bench = placed(&format!("store-words-taken-back-{is_yes}"), &[app], &[("theme.zip", &archive)]);
        bench.app.sd.mkdirs("/3ds/lantern").unwrap();
        bench.app.sd.write_all(mine, b"mine").unwrap();
        option(&mut bench, "Install");
        assert_eq!(lines(&prompt(&mut bench))[0], "Deletes settings.ini");
        answer(&mut bench, Key::Y);
        prompt(&mut bench);
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        if !is_yes {
            assert_eq!(question(&mut bench).title, "Replace files?");
            assert_eq!(value(&every_fact(&mut bench), "Replaces"), Some(mine));
            answer(&mut bench, Key::B);
        }
        finish(&mut bench);
        let left: &[u8] = if is_yes { b"new" } else { b"mine" };
        assert_eq!((asked(&mut bench), on_card(&bench, mine).as_deref()), (None, Some(left)));
    }
}

#[test]
fn a_stores_question_is_left_without_a_run() {
    let mut bench = placed("store-words-left", &[with_steps(&asking_for("Go on?", "/a"))], &[]);
    run(&mut bench, "Install");
    assert_eq!(prompt(&mut bench).alternative.map(|command| command.label).as_deref(), Some("Cancel"));
    answer(&mut bench, Key::X);
    assert_eq!((asked(&mut bench), is_untouched(&bench), bench.toast()), (None, true, None));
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
