//! The test crash, from row to log.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::config::Settings;
use server::platform::Fs;
use server::state::{self, Job, Kind, Reach, Subject};
use ui::model::{Bottom, Tab, Touch};

use super::*;
use crate::crash::tests::{console, panics, panics_apart, told};
use crate::nav::Flow;
use crate::nav::tests::{answer, pass_guard};
use crate::tests::{Bench, Fake, answered};

/// More rows than any of these menus holds.
const ROWS_AT_MOST: usize = 30;

fn select(bench: &mut Bench, label: Label) {
    for _ in 0..ROWS_AT_MOST {
        let Bottom::Menu(menu) = bench.screens().1.body else { panic!("no menu") };
        if menu.rows.cursor.is_some_and(|at| menu.rows.rows[at].name == language::text(label)) {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("no row {}", language::text(label));
}

/// Debug with its cursor on Test crash.
fn at_row(sd: &Arc<dyn Fs>) -> Bench {
    let mut bench = Bench::on_card(sd.clone(), &Settings { is_debug: true, ..answered() }, Fake::new());
    bench.tap(Touch::Tab(Tab::System));
    select(&mut bench, Label::MenuDebug);
    bench.press(Key::A);
    select(&mut bench, Label::DebugRowTestCrash);
    bench
}

/// Presses the row; true when it asks what to crash.
fn asks(bench: &mut Bench) -> bool {
    bench.press(Key::A);
    matches!(bench.nav.ask, Some(Ask::TestCrash))
}

/// The lines of the open refusal, closed after.
fn refused(bench: &mut Bench) -> Vec<String> {
    let Some(Ask::Blocked { name, why: why @ Blocked::Crash { .. } }) = &bench.nav.ask else { panic!("not refused") };
    let prompt = prompts::blocked(name, why);
    assert_eq!(prompt.title, language::text(Label::PromptCannotCrash));
    assert!(prompt.confirm.is_none() && prompt.choices.is_empty());
    bench.press(Key::B);
    assert!(bench.nav.ask.is_none());
    prompt.lines.into_iter().map(|line| line.text).collect()
}

fn begun(bench: &Bench, kind: Kind) -> state::Active {
    bench.app.state.begin(Job::new(kind, Subject::Name("a.cia".into())), 9, Reach::Anywhere)
}

#[test]
fn the_row_asks_and_leaving_the_question_crashes_nothing() {
    let sd = console("crash-asked");
    let mut bench = at_row(&sd);
    // Up from the first button is Cancel.
    for leaving in [&[Key::B][..], &[Key::Up, Key::A]] {
        assert!(asks(&mut bench));
        for early in [Key::A, SCREEN] {
            bench.press(early);
            assert!(matches!(bench.nav.ask, Some(Ask::TestCrash)), "{early:?} came with the question");
        }
        pass_guard(&mut bench);
        leaving.iter().for_each(|key| _ = bench.press(*key));
        assert!(bench.nav.ask.is_none(), "{leaving:?}");
    }
    assert!(told(&sd).is_empty());
}

#[test]
fn the_question_says_what_each_crash_does() {
    let prompt = prompt();
    let lines: Vec<&str> = prompt.lines.iter().map(|line| line.text.as_str()).collect();
    let said = [Label::PromptCrashWorker, Label::PromptCrashScreen, Label::PromptCrashTold];
    assert_eq!(lines, said.map(language::text));
    let buttons: Vec<_> = prompt.choices.iter().map(|own| (own.key, own.label.as_str())).collect();
    let named = |key: Key, label: Label| (Some(key), language::text(label));
    assert_eq!(buttons, [named(WORKER, Label::ButtonCrashWorker), named(SCREEN, Label::ButtonCrashScreen)]);
}

#[test]
fn every_kind_of_job_refuses_the_row_and_an_open_question() {
    let sd = console("crash-busy");
    let mut bench = at_row(&sd);
    for kind in Kind::ALL {
        let job = begun(&bench, kind);
        assert!(!asks(&mut bench), "{kind:?}");
        let named = state::running([kind], language::locale());
        assert_eq!(refused(&mut bench)[0], language::fill(Label::PromptRestartRunning, &[&named]));
        drop(job);
        for key in [WORKER, SCREEN] {
            assert!(asks(&mut bench), "{kind:?} ended");
            let job = begun(&bench, kind);
            answer(&mut bench, key);
            refused(&mut bench);
            drop(job);
        }
    }
    assert!(told(&sd).is_empty());
}

#[test]
fn an_updates_work_that_no_job_lists_refuses_too() {
    let sd = console("crash-update");
    let mut bench = at_row(&sd);
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.app.delete_update();
    assert!(bench.app.homebrew.is_writing() && !asks(&mut bench));
    assert_eq!(refused(&mut bench)[0], language::text(Label::PromptInstallRunning));
    drop(held);
    bench.fake.workers.settle();
    assert!(asks(&mut bench));
    answer(&mut bench, Key::B);
    bench.app.homebrew.mark_downloading("9.9.9");
    assert!(!asks(&mut bench));
    refused(&mut bench);
}

#[test]
fn a_setting_still_being_saved_refuses_the_row_and_an_open_question() {
    let sd = console("crash-saving");
    let mut bench = at_row(&sd);
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    for key in [WORKER, SCREEN] {
        assert!(asks(&mut bench), "{key:?}: saved");
        let held = bench.fake.lane_pause.hold();
        bench.app.update_settings(|settings| settings.has_status_marks = !settings.has_status_marks);
        answer(&mut bench, key);
        assert_eq!(refused(&mut bench)[0], language::text(Label::PromptInstallRunning), "{key:?}");
        assert!(!asks(&mut bench), "{key:?}: the row");
        refused(&mut bench);
        drop(held);
        bench.fake.workers.settle();
    }
    assert!(asks(&mut bench) && told(&sd).is_empty());
}

#[test]
fn a_worker_crashes_on_its_own_thread_and_the_app_goes_on() {
    let sd = console("crash-worker");
    let mut bench = at_row(&sd);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    assert!(asks(&mut bench));
    panics_apart("crash-worker", || {
        assert!(matches!(answer(&mut bench, WORKER), Flow::Stay));
        bench.fake.workers.settle();
    });
    assert!(bench.nav.ask.is_none() && asks(&mut bench), "the page still answers");
    let found = told(&sd);
    assert!(found.len() == 1 && found[0].starts_with("PANIC earlier, lane at app/src/crash.rs:"), "{found:?}");
    assert!(found[0].ends_with(&format!(": {}", language::text(Label::DebugRowTestCrash))), "{found:?}");
    assert!(told(&sd).is_empty(), "told again");
}

#[test]
fn the_screen_crashes_on_the_thread_that_took_the_press() {
    let sd = console("crash-screen");
    let mut bench = at_row(&sd);
    // A worker's crash would end apart, and pass here.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    crash::name_thread(crash::SCREEN);
    assert!(asks(&mut bench));
    panics("crash-screen", || drop(answer(&mut bench, SCREEN)));
    let found = told(&sd);
    assert!(found.len() == 1 && found[0].starts_with("PANIC earlier, screen at app/src/crash.rs:"), "{found:?}");
    assert!(told(&sd).is_empty(), "told again");
}

#[test]
fn a_worker_that_does_not_start_is_said_and_logged() {
    let sd = console("crash-no-thread");
    let mut bench = at_row(&sd);
    assert!(asks(&mut bench));
    bench.fake.is_full.store(true, Ordering::Relaxed);
    answer(&mut bench, WORKER);
    assert!(bench.app.refusals.take_toast().is_some_and(|raised| raised.toast == Toast::NotStarted));
    assert!(bench.logged().contains("START lane: "), "{}", bench.logged());
}
