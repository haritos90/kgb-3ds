//! What ends the app waits for a half-typed text.

use std::sync::atomic::Ordering;
use std::time::Instant;

use server::config::AppUpdates;
use server::state::Leave;
use server::storage::LAST_LINKS_FILE;
use ui::model::{Key, Tab, Top, Touch};

use crate::nav::files::actions::Action;
use crate::nav::files::edit::tests::pump;
use crate::nav::files::edit::tests::type_by_touch;
use crate::nav::tests::{answer, choose, confirm, files, on, prompt, typed_line};
use crate::nav::{Ask, link};
use crate::platform::UpdateStage;
use crate::tests::{Bench, Fake, NEWER, OWN, launched, package, site, stand_in, wait_until};
use crate::whole::FsExt;

const OLD: &str = "quarry.cia";
const TYPED: &str = "quarrys.cia";
/// What the first tab's keys add to `https://`.
const LINK: &str = "files.example/a.cia";

/// Types one letter into the name of `OLD`.
fn rename(bench: &mut Bench) {
    choose(bench, OLD, Action::Rename);
    type_by_touch(bench, "s");
}

/// Files with a new name for `OLD` half typed.
fn naming(name: &str) -> Bench {
    let mut bench = files(name, &[OLD]);
    rename(&mut bench);
    bench
}

/// Types `LINK` on the first tab.
fn type_link(bench: &mut Bench) {
    bench.press(Key::Y);
    answer(bench, link::TYPE);
    type_by_touch(bench, LINK);
}

/// The keys closed over the question `LINK` raises.
fn asks_about_link(bench: &Bench) -> bool {
    typed_line(bench).is_none() && matches!(bench.nav.ask, Some(Ask::InstallLinks { .. }))
}

/// Presses the open question's own way on.
fn agree(bench: &mut Bench) {
    let key = prompt(bench).confirm.expect("a way on").key;
    answer(bench, key);
}

/// A second passes, in which the app does not leave.
fn second(bench: &mut Bench) {
    bench.app.tick_homebrew(true, Instant::now());
    bench.nav.tick(&bench.app, true);
    assert!(!leaves(bench));
}

fn has_begun_installing(bench: &Bench) -> bool {
    bench.app.is_installing_update() || !bench.app.state.finished_installs().is_empty()
}

fn text(bench: &Bench) -> Option<String> {
    typed_line(bench).map(|(_, text)| text)
}

/// Frames pass; whether one of them ends the app.
fn leaves(bench: &mut Bench) -> bool {
    (0..4).any(|_| {
        let is_leaving = bench.nav.is_leaving(&bench.app);
        bench.screens();
        is_leaving
    })
}

#[test]
fn a_due_leave_waits_for_a_name_and_asks_nothing() {
    for leave in Leave::ALL {
        for is_done in [true, false] {
            let mut bench = naming(&format!("held-name-{leave:?}-{is_done}"));
            bench.nav.plan.set(Some(leave));
            assert!(!leaves(&mut bench) && !bench.nav.is_counting(), "{leave:?} left the name behind");
            assert!(bench.nav.ask.is_none() && text(&bench).as_deref() == Some(TYPED), "{leave:?}: the keys stay");
            if is_done {
                confirm(&mut bench);
            } else {
                bench.press(Key::B);
            }
            let is_gone = leaves(&mut bench);
            assert_eq!((is_gone, bench.nav.is_counting()), (leave == Leave::Exit, leave != Leave::Exit), "{leave:?}");
            assert_eq!(bench.app.sd.stat("/quarrys.cia").is_ok(), is_done, "{leave:?}");
        }
    }
}

#[test]
fn a_due_leave_waits_for_a_link_and_not_for_a_search() {
    let mut bench = on("held-link", Tab::Home);
    bench.press(Key::Y);
    answer(&mut bench, link::TYPE);
    bench.nav.plan.set(Some(Leave::Exit));
    assert!(!leaves(&mut bench) && typed_line(&bench).is_some());
    bench.press(Key::B);
    assert!(leaves(&mut bench));
    let mut bench = files("held-search", &[OLD]);
    bench.tap(Touch::Search);
    bench.nav.plan.set(Some(Leave::Exit));
    assert!(leaves(&mut bench), "a search is no loss");
}

#[test]
fn a_downloaded_update_waits_for_a_name() {
    let fake = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    let mut bench = launched("held-name-install", AppUpdates::Install, fake);
    bench.app.sd.write_all("/quarry.cia", b"data").unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    rename(&mut bench);
    bench.tick();
    assert!(bench.app.homebrew.has_ready(), "downloaded");
    second(&mut bench);
    assert!(!has_begun_installing(&bench) && text(&bench).as_deref() == Some(TYPED), "installed over the name");
    bench.press(Key::B);
    second(&mut bench);
    assert!(bench.installed());
}

#[test]
fn a_due_leave_waits_for_the_question_a_typed_link_raises() {
    for leave in Leave::ALL {
        let mut bench = on(&format!("held-question-{leave:?}"), Tab::Home);
        type_link(&mut bench);
        bench.nav.plan.set(Some(leave));
        confirm(&mut bench);
        assert!(!leaves(&mut bench) && !bench.nav.is_counting(), "{leave:?} left the link behind");
        assert!(asks_about_link(&bench) && bench.app.state.holds_unsaved_text(), "{leave:?}");
        assert!(!bench.nav.holds_screens(&bench.app), "left open, it keeps no screen lit");
        answer(&mut bench, Key::B);
        let is_gone = leaves(&mut bench);
        assert_eq!((is_gone, bench.nav.is_counting()), (leave == Leave::Exit, leave != Leave::Exit), "{leave:?}");
        assert!(!bench.app.state.holds_unsaved_text());
    }
}

#[test]
fn a_due_leave_waits_until_agreed_links_are_jobs() {
    let mut bench = on("held-queueing", Tab::Home);
    type_link(&mut bench);
    bench.nav.plan.set(Some(Leave::Exit));
    confirm(&mut bench);
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    agree(&mut bench);
    assert!(bench.nav.ask.is_none() && !leaves(&mut bench), "nothing is queued yet");
    drop(held);
    wait_until(|| leaves(&mut bench), "the install's end");
    assert_eq!(bench.app.sd.read_all(LAST_LINKS_FILE).unwrap(), format!("https://{LINK}\n").as_bytes());
}

#[test]
fn a_due_leave_waits_until_a_typed_name_is_on_the_card() {
    let mut bench = naming("held-renaming");
    bench.nav.plan.set(Some(Leave::Exit));
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    confirm(&mut bench);
    assert!(text(&bench).is_none() && !leaves(&mut bench), "the rename has not ended");
    drop(held);
    wait_until(|| leaves(&mut bench), "the rename's end");
    assert!(bench.app.sd.stat("/quarrys.cia").is_ok());
}

#[test]
fn a_due_leave_waits_for_each_question_about_a_typed_name() {
    let mut bench = files("held-warnings", &[]);
    bench.app.sd.mkdirs("/Nintendo 3DS").unwrap();
    bench.app.sd.write_all("/Nintendo 3DS/quarry.cia", b"data").unwrap();
    bench.nav.show_file(&mut bench.app, "/Nintendo 3DS/quarry.cia");
    pump(&mut bench);
    rename(&mut bench);
    bench.nav.plan.set(Some(Leave::Exit));
    confirm(&mut bench);
    let Some(Ask::ChangeTitleData(change)) = bench.nav.ask.take() else { panic!("no warning") };
    bench.nav.ask = Some(Ask::BreakIcons { change, icons: 1 });
    bench.nav.ask_changed();
    assert!(!leaves(&mut bench));
    agree(&mut bench);
    assert!(!leaves(&mut bench) && matches!(bench.nav.ask, Some(Ask::ChangeTitleData(_))), "the next question");
    agree(&mut bench);
    assert!(leaves(&mut bench) && bench.app.sd.stat("/Nintendo 3DS/quarrys.cia").is_ok());
}

#[test]
fn a_downloaded_update_waits_for_a_typed_link_s_question() {
    let fake = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    let mut bench = launched("held-question-install", AppUpdates::Install, fake);
    bench.tap(Touch::Tab(Tab::Home));
    bench.screens();
    type_link(&mut bench);
    bench.tick();
    assert!(bench.app.homebrew.has_ready(), "downloaded");
    confirm(&mut bench);
    second(&mut bench);
    assert!(!has_begun_installing(&bench) && asks_about_link(&bench), "installed over the question");
    answer(&mut bench, Key::B);
    second(&mut bench);
    assert!(bench.installed());
}

#[test]
fn an_installed_update_restarts_only_once_the_name_is_done() {
    let mut bench = naming("held-name-updated");
    bench.fake.update_stage.store(UpdateStage::Updated as u8, Ordering::Relaxed);
    assert!(!leaves(&mut bench));
    type_by_touch(&mut bench, "x");
    assert_eq!(text(&bench).as_deref(), Some("quarrysx.cia"), "the keys go on");
    confirm(&mut bench);
    leaves(&mut bench);
    assert!(bench.app.sd.stat("/quarrysx.cia").is_ok());
    assert!(matches!(bench.screens().0.body, Top::Notice(_)), "then it says that it restarts");
}

#[test]
fn a_page_may_not_restart_the_console_over_a_name() {
    let mut bench = naming("held-name-page");
    assert!(!leaves(&mut bench) && bench.app.state.holds_unsaved_text());
    bench.press(Key::B);
    assert!(!leaves(&mut bench) && !bench.app.state.holds_unsaved_text());
}
