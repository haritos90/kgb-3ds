//! What ends the app by itself waits for the text.

use std::sync::atomic::Ordering;
use std::time::Instant;

use server::config::AppUpdates;
use server::platform::Power;
use server::state::{Job, JobEnd, Kind, Leave, Reach, Subject};
use ui::Label;
use ui::model::{Key, Tab, Top, Touch};

use super::*;
use crate::buttons::Buttons;
use crate::language;
use crate::nav::files::edit::DISCARD;
use crate::nav::release::Release;
use crate::nav::tests::{answer, on};
use crate::nav::when_done::Words;
use crate::nav::{Ask, Keys};
use crate::platform::UpdateStage;
use crate::remote::Source;
use crate::tests::{Fake, NEWER, OWN, launched, package, site, stand_in};

/// Frames pass; whether one of them ends the app.
fn leaves(bench: &mut Bench) -> bool {
    (0..4).any(|_| {
        let is_leaving = bench.nav.is_leaving(&bench.app);
        bench.screens();
        is_leaving
    })
}

fn asks_to_save(bench: &Bench) -> bool {
    matches!(bench.nav.ask, Some(Ask::SaveChanges(_)))
}

/// A letter typed; `leave` planned, its last Activity over.
fn due(name: &str, leave: Leave) -> Bench {
    let mut bench = editing(name);
    let job = Job::new(Kind::Install, Subject::Name("a.cia".into()));
    let active = bench.app.state.begin(job, 1, Reach::Anywhere);
    bench.nav.plan.set(Some(leave));
    tap_letter(&mut bench, 'q');
    assert!(!leaves(&mut bench) && bench.nav.ask.is_none(), "an Activity runs");
    active.end(JobEnd::Done);
    bench
}

#[test]
fn a_due_leave_waits_for_unsaved_text_and_asks_once() {
    for leave in Leave::ALL {
        let mut bench = due(&format!("held-{leave:?}"), leave);
        assert!(!leaves(&mut bench) && !bench.nav.is_counting(), "{leave:?} left the text behind");
        assert!(asks_to_save(&bench), "{leave:?}");
        let (_, name, lines) = asked(&mut bench);
        assert_eq!(name, NAME);
        assert_eq!(lines, [leave.effect(), Label::PromptOldInUndo].map(language::string));
        bench.press(Key::B);
        assert!(!leaves(&mut bench) && bench.nav.ask.is_none(), "{leave:?} asked again");
        tap_letter(&mut bench, 'z');
        assert!(!leaves(&mut bench) && bench.nav.ask.is_none(), "{leave:?} asked while typing");
        bench.press(Key::Y);
        let is_gone = leaves(&mut bench);
        assert_eq!(on_card(&bench, PATH), format!("qz{TEXT}"));
        assert_eq!((is_gone, bench.nav.is_counting()), (leave == Leave::Exit, leave != Leave::Exit), "{leave:?}");
    }
}

#[test]
fn save_and_discard_both_let_the_due_leave_go_on() {
    for (key, name, kept) in [(Key::Y, "held-save", format!("q{TEXT}")), (DISCARD, "held-discard", TEXT.to_string())] {
        let mut bench = due(name, Leave::Exit);
        assert!(!leaves(&mut bench) && asks_to_save(&bench), "{name}");
        answer(&mut bench, key);
        assert!(leaves(&mut bench), "{name}");
        assert_eq!(on_card(&bench, PATH), kept, "{name}");
    }
}

#[test]
fn a_plan_a_page_makes_waits_for_the_text_too() {
    let mut bench = editing("held-page");
    tap_letter(&mut bench, 'q');
    assert!(!leaves(&mut bench));
    bench.app.state.plan_when_done(Some(Leave::Exit));
    assert!(!leaves(&mut bench) && asks_to_save(&bench));
}

#[test]
fn a_page_keeps_no_text_from_what_the_console_planned() {
    let from_page = |bench: &mut Bench| {
        let bit = Buttons::from(Key::B);
        bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
    };
    let mut bench = due("held-page-b", Leave::Exit);
    assert!(!leaves(&mut bench) && asks_to_save(&bench));
    from_page(&mut bench);
    assert!(asks_to_save(&bench), "it came up for the console");
    bench.press(Key::B);
    assert!(!asks_to_save(&bench), "the console may");
    bench.press(Key::B);
    assert!(asks_to_save(&bench));
    from_page(&mut bench);
    assert!(!asks_to_save(&bench), "one asked for is closed only");
}

#[test]
fn a_page_learns_of_the_text_while_it_is_unsaved() {
    let mut bench = editing("held-told");
    assert!(!leaves(&mut bench) && !bench.app.state.holds_unsaved_text());
    tap_letter(&mut bench, 'q');
    assert!(!leaves(&mut bench) && bench.app.state.holds_unsaved_text());
    bench.press(Key::Y);
    assert!(!leaves(&mut bench) && !bench.app.state.holds_unsaved_text());
}

#[test]
fn a_dropped_plan_takes_its_question_along() {
    let mut bench = due("held-dropped", Leave::PowerOff);
    assert!(!leaves(&mut bench) && asks_to_save(&bench));
    bench.app.state.plan_when_done(None);
    assert!(!leaves(&mut bench) && bench.nav.ask.is_none());
    assert_eq!(text(&bench), format!("q{TEXT}"));
}

#[test]
fn a_question_of_its_own_lets_the_screens_go_dark() {
    let mut bench = due("held-dark", Leave::Exit);
    assert!(!leaves(&mut bench) && asks_to_save(&bench));
    assert!(!bench.nav.holds_screens(&bench.app));
    bench.press(Key::B);
    bench.press(Key::B);
    assert!(asks_to_save(&bench) && bench.nav.holds_screens(&bench.app), "one asked for holds them");
}

#[test]
fn a_running_save_holds_the_due_leave() {
    let mut bench = due("held-saving", Leave::Exit);
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.press(Key::Y);
    assert!(!leaves(&mut bench) && bench.nav.ask.is_none(), "the save has not ended");
    drop(held);
    while !leaves(&mut bench) {
        std::thread::yield_now();
    }
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
}

#[test]
fn a_question_that_loses_no_text_holds_no_due_leave() {
    let mut bench = on("held-other-question", Tab::Home);
    bench.nav.open(Ask::Power(Power::Reboot));
    bench.nav.plan.set(Some(Leave::Exit));
    assert!(leaves(&mut bench));
}

#[test]
fn a_discard_before_exit_after_is_not_asked_about_again() {
    let mut bench = editing("held-exit-after");
    tap_letter(&mut bench, 'q');
    let job = Job::new(Kind::Install, Subject::Name("a.cia".into()));
    let active = bench.app.state.begin(job, 1, Reach::Anywhere);
    bench.press(Key::Start);
    assert!(asks_to_save(&bench));
    answer(&mut bench, DISCARD);
    assert!(matches!(bench.nav.ask, Some(Ask::Hold { .. })), "work runs");
    answer(&mut bench, Key::Y);
    active.end(JobEnd::Done);
    assert!(leaves(&mut bench), "the text was given up already");
}

/// A release downloaded beside the editor, a letter typed.
fn typing_beside_a_release(name: &str, updates: AppUpdates) -> Bench {
    let mut bench = launched(name, updates, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.app.sd.write_all(PATH, TEXT.as_bytes()).unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    open(&mut bench, NAME);
    tap_letter(&mut bench, 'q');
    bench.tick();
    assert!(bench.app.homebrew.has_ready(), "downloaded");
    bench
}

/// A second of the loop: checks, then the screens.
fn second(bench: &mut Bench) {
    bench.app.tick_homebrew(true, Instant::now());
    bench.nav.tick(&bench.app, true);
    assert!(!leaves(bench));
}

fn has_begun_installing(bench: &Bench) -> bool {
    bench.app.is_installing_update() || !bench.app.state.finished_installs().is_empty()
}

#[test]
fn the_automatic_install_waits_silently_for_the_text() {
    let mut bench = typing_beside_a_release("held-install", AppUpdates::Install);
    second(&mut bench);
    assert!(!has_begun_installing(&bench), "installed over unsaved text");
    assert!(bench.nav.ask.is_none(), "and says nothing");
    bench.press(Key::B);
    answer(&mut bench, DISCARD);
    second(&mut bench);
    assert!(bench.installed());
}

#[test]
fn install_update_does_not_rise_over_the_editor() {
    let mut bench = typing_beside_a_release("held-offer", AppUpdates::Download);
    second(&mut bench);
    assert!(bench.nav.ask.is_none(), "asked over the editor");
    bench.press(Key::B);
    answer(&mut bench, DISCARD);
    second(&mut bench);
    assert!(matches!(bench.nav.ask, Some(Ask::Release(_))), "asked once the editor closed");
}

#[test]
fn install_update_confirmed_over_unsaved_text_asks_to_save_first() {
    let mut bench = typing_beside_a_release("held-confirmed", AppUpdates::Download);
    let release = Release::of(&bench.app, true).unwrap();
    bench.nav.open(Ask::Release(release));
    answer(&mut bench, Key::Y);
    assert!(!leaves(&mut bench) && !has_begun_installing(&bench), "installed over unsaved text");
    assert!(asks_to_save(&bench));
    let (_, _, lines) = asked(&mut bench);
    assert_eq!(lines, [Label::PromptUpdateRestarts, Label::PromptOldInUndo].map(language::string));
    answer(&mut bench, Key::Y);
    assert!(!leaves(&mut bench));
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
    assert!(bench.installed(), "and then it installs");
}

#[test]
fn keeping_the_text_calls_off_the_confirmed_install() {
    let mut bench = typing_beside_a_release("held-called-off", AppUpdates::Download);
    let release = Release::of(&bench.app, true).unwrap();
    bench.nav.open(Ask::Release(release));
    answer(&mut bench, Key::Y);
    assert!(!leaves(&mut bench) && asks_to_save(&bench));
    answer(&mut bench, Key::B);
    bench.press(Key::Y);
    assert!(!leaves(&mut bench));
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
    assert!(!has_begun_installing(&bench), "a later save installed the update");
    assert!(bench.app.homebrew.has_ready() && bench.nav.ask.is_none(), "System still offers it");
}

#[test]
fn an_installed_update_gives_the_editor_back_until_the_text_is_settled() {
    let mut bench = editing("held-update");
    tap_letter(&mut bench, 'q');
    bench.fake.update_stage.store(UpdateStage::Updated as u8, Ordering::Relaxed);
    assert!(!leaves(&mut bench) && asks_to_save(&bench));
    assert!(page(&mut bench).is_unsaved, "the text shows");
    let (_, _, lines) = asked(&mut bench);
    assert_eq!(lines, [Label::PromptUpdateRestarts, Label::PromptOldInUndo].map(language::string));
    answer(&mut bench, DISCARD);
    leaves(&mut bench);
    let (top, _) = bench.screens();
    assert!(matches!(top.body, Top::Notice(_)), "then it says that it restarts");
}
