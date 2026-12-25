//! What ends the app waits for a half-typed text.

use std::sync::atomic::Ordering;
use std::time::Instant;

use server::config::AppUpdates;
use server::state::Leave;
use ui::model::{Key, Tab, Top, Touch};

use crate::nav::files::actions::Action;
use crate::nav::files::edit::tests::type_by_touch;
use crate::nav::link;
use crate::nav::tests::{answer, choose, confirm, files, on, typed_line};
use crate::platform::UpdateStage;
use crate::tests::{Bench, Fake, NEWER, OWN, launched, package, site, stand_in};
use crate::whole::FsExt;

const OLD: &str = "quarry.cia";
const TYPED: &str = "quarrys.cia";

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
    let second = |bench: &mut Bench| {
        bench.app.tick_homebrew(true, Instant::now());
        bench.nav.tick(&bench.app, true);
        assert!(!leaves(bench));
    };
    second(&mut bench);
    let has_begun = bench.app.is_installing_update() || !bench.app.state.finished_installs().is_empty();
    assert!(!has_begun && text(&bench).as_deref() == Some(TYPED), "installed over the name");
    bench.press(Key::B);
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
