use server::toast::Toast;
use ui::model::{Key, Tab, Touch};
use ui::pace::Pace;

use crate::buttons::Buttons;
use crate::nav::files::actions::Action;
use crate::nav::files::prompts::Blocked;
use crate::nav::tests::{choose, confirm, files, listed, prompt, select, words};
use crate::nav::{Flow, Keys};
use crate::whole::FsExt;

#[test]
fn a_rename_onto_a_taken_name_says_why() {
    let mut bench = files("rename-taken", &["a.txt", "b.txt"]);
    assert!(matches!(choose(&mut bench, "a.txt", Action::Rename), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("b.txt".into()));
    assert_eq!(bench.toast().as_deref(), Some("Not renamed: destination exists"));
    assert_eq!(bench.logged(), "RENAME b.txt: destination exists");
    assert_eq!(listed(&mut bench), ["3ds", "a.txt", "b.txt"]);
}

#[test]
fn a_name_the_card_refuses_says_so() {
    let mut bench = files("rename-refused", &["a.txt"]);
    assert!(matches!(choose(&mut bench, "a.txt", Action::Rename), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("a?b".into()));
    assert_eq!(bench.toast().as_deref(), Some("Name not allowed: a?b"));
    assert_eq!(bench.logged(), "RENAME a?b: invalid path");
}

#[test]
fn a_new_folder_on_a_taken_name_says_why() {
    let mut bench = files("new-taken", &["a.txt"]);
    choose(&mut bench, "a.txt", Action::New);
    assert!(matches!(confirm(&mut bench), Flow::Type(_)), "Y names a folder");
    bench.nav.typed(&bench.app, Some("a.txt".into()));
    let toast = bench.toast().expect("a toast");
    let logged = bench.logged();
    assert_eq!(toast, "Not created: exists already");
    assert!(logged.starts_with("MKDIR a.txt: exists already"), "{logged}");
}

#[test]
fn files_shows_the_undo_space_and_changes_nothing_in_it() {
    let mut bench = files("undo-space", &["a.txt"]);
    bench.app.sd.mkdirs("/3ds/kgb/undo/4").unwrap();
    bench.app.sd.write_all("/3ds/kgb/undo/4/0", b"kept").unwrap();
    assert!(matches!(choose(&mut bench, "a.txt", Action::GoTo), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("/3ds/kgb/undo/4".into()));
    let none = Buttons::empty();
    bench.keys(&Keys::new(none, none, none, (none, 0), None));
    assert_eq!(listed(&mut bench), ["0"]);
    choose(&mut bench, "0", Action::Delete);
    confirm(&mut bench);
    assert_eq!(bench.toast().as_deref(), Some("Not changed: kept for undo only"));
    assert_eq!(bench.logged(), "DELETE 0: kept for undo only");
    assert!(matches!(choose(&mut bench, "0", Action::Rename), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("1".into()));
    assert_eq!(bench.logged(), "RENAME 1: kept for undo only");
    assert_eq!(listed(&mut bench), ["0"]);
    choose(&mut bench, "0", Action::Copy);
    choose(&mut bench, "0", Action::GoTo);
    bench.nav.typed(&bench.app, Some("/".into()));
    bench.keys(&Keys::new(none, none, none, (none, 0), None));
    choose(&mut bench, "a.txt", Action::Paste);
    assert_eq!(bench.toast().as_deref(), Some("Not changed: kept for undo only"));
    assert!(bench.app.sd.stat("/0").is_err(), "nothing is copied out");
}

#[test]
fn go_to_reads_dots_as_the_card_does_and_still_refuses_undo_changes() {
    let mut bench = files("undo-dots", &["a.txt"]);
    bench.app.sd.mkdirs("/3ds/kgb/undo/4").unwrap();
    bench.app.sd.write_all("/3ds/kgb/undo/4/0", b"kept").unwrap();
    assert!(matches!(choose(&mut bench, "a.txt", Action::GoTo), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("/3ds/kgb/..".into()));
    assert_eq!(bench.toast().as_deref(), Some("No such folder: /3ds/kgb/.."));
    assert!(matches!(choose(&mut bench, "a.txt", Action::GoTo), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("/3ds/./kgb//undo. /4/".into()));
    let none = Buttons::empty();
    bench.keys(&Keys::new(none, none, none, (none, 0), None));
    assert_eq!(listed(&mut bench), ["0"]);
    choose(&mut bench, "0", Action::Delete);
    confirm(&mut bench);
    assert_eq!(bench.toast().as_deref(), Some("Not changed: kept for undo only"));
    assert!(bench.app.sd.stat("/3ds/kgb/undo/4/0").is_ok());
}

#[test]
fn a_folder_that_is_not_there_says_so() {
    let mut bench = files("go-to-missing", &["a.txt"]);
    assert!(matches!(choose(&mut bench, "a.txt", Action::GoTo), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("/nowhere/deep".into()));
    assert_eq!(bench.toast().as_deref(), Some("No such folder: /nowhere/deep"));
    assert_eq!(bench.logged(), "OPEN /nowhere/deep: no such folder");
    assert_eq!(listed(&mut bench), ["3ds", "a.txt"], "the folder shown stays");
}

#[test]
fn an_install_already_queued_says_so() {
    let mut bench = files("install-queued", &["game.cia"]);
    let installer = bench.app.installer().unwrap();
    let held = installer.hold().unwrap();
    // The same name in another folder is another package.
    let mut package = crate::tests::package();
    package[0x21CC..0x21D4].copy_from_slice(&0x0004_0000_0000_2000u64.to_be_bytes());
    bench.app.sd.mkdirs("/b").unwrap();
    for path in ["/game.cia", "/b/game.cia"] {
        bench.app.sd.write_all(path, &package).unwrap();
    }
    installer.install_file("/b/game.cia", "game.cia", false).unwrap();
    select(&mut bench, "game.cia");
    bench.press(Key::A);
    assert!(prompt(&mut bench).confirm.is_some(), "the install prompt");
    confirm(&mut bench);
    assert_eq!((bench.toast(), bench.app.state.transfers().len()), (None, 2));
    bench.press(Key::A);
    confirm(&mut bench);
    assert_eq!(bench.toast().as_deref(), Some("Queued already: game.cia"));
    assert_eq!(bench.logged(), "QUEUE game.cia: queued already");
    assert_eq!(bench.app.state.transfers().len(), 2);
    bench.app.state.cancel_installs(true);
    drop(held);
}

#[test]
fn an_install_the_installer_refuses_opens_its_prompt() {
    let mut bench = files("install-refused", &["game.cia"]);
    select(&mut bench, "game.cia");
    bench.press(Key::A);
    confirm(&mut bench);
    let refused = prompt(&mut bench);
    let (title, name, lines) = words(&refused);
    assert_eq!((title.as_str(), name.as_str()), ("Cannot install", "game.cia"));
    assert_eq!(lines, ["Invalid CIA header", "Check the package file"], "the cause and the way out");
    assert!(refused.confirm.is_none(), "one button, which goes back");
    assert_eq!(bench.logged(), "INSTALL game.cia: invalid CIA header");
    bench.press(Key::B);
    assert!(bench.screens().1.prompt.is_none());
}

#[test]
fn a_full_thread_table_says_so() {
    let mut bench = files("no-thread", &["a.txt"]);
    choose(&mut bench, "a.txt", Action::Delete);
    bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    confirm(&mut bench);
    assert_eq!(bench.toast().as_deref(), Some("Not started: no thread free"));
    assert_eq!(bench.logged(), "START Delete a.txt: no thread free");
    assert!(bench.app.sd.stat("/a.txt").is_ok(), "nothing was deleted");
}

#[test]
fn undo_with_nothing_to_undo_says_so() {
    let mut bench = files("undo-nothing", &["a.txt"]);
    choose(&mut bench, "a.txt", Action::Undo);
    let raised = bench.app.refusals.take_toast().expect("a toast");
    assert_eq!(raised.text(), "Nothing to undo here");
    assert_eq!(raised.toast.kind(), server::toast::Kind::Info);
    assert_eq!(bench.logged(), "UNDO /: nothing to undo");
}

#[test]
fn a_workers_notice_asks_for_a_frame_on_every_tab() {
    let (mut bench, mut still) = (files("notice-frame", &["a.txt"]), 0);
    for tab in [Tab::Home, Tab::Files, Tab::Titles, Tab::Store, Tab::Music, Tab::System] {
        bench.tap(Touch::Tab(tab));
        bench.screens();
        let paces = loop {
            let second = bench.app.state.uptime().as_secs();
            let before = bench.nav.pace(&bench.app, &bench.view);
            bench.app.refusals.toast(Toast::UpdateFound, &["99.0.0"]);
            // Each second draws Home anew: only within one it tells.
            if bench.app.state.uptime().as_secs() == second {
                break (before, bench.nav.pace(&bench.app, &bench.view));
            }
        };
        // A moving screen draws anyway.
        let is_moving = paces.1 == Pace::Moving;
        assert!(is_moving || paces.0 != paces.1, "{tab:?}: the notice would wait");
        still += usize::from(!is_moving);
        assert!(bench.toast().is_some());
    }
    assert!(still > 0, "every tab moves");
}

#[test]
fn a_refusal_prompt_waits_for_the_open_one() {
    let mut bench = files("prompt-waits", &["a.txt"]);
    choose(&mut bench, "a.txt", Action::Delete);
    bench.app.refusals.block("a.txt", Blocked::Unreadable);
    let (title, ..) = words(&prompt(&mut bench));
    assert_ne!(title, "Cannot read file", "the delete prompt stays");
    bench.press(Key::B);
    let (title, name, _) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str()), ("Cannot read file", "a.txt"));
}
