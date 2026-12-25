use std::time::Instant;

use server::config::{AppUpdates, Question, Settings};
use server::storage::SETTINGS_FILE;
use server::time::Formats;
use ui::model::Key;

use crate::period::CONFIRM_GUARD;
use crate::tests::{Bench, PATIENCE};
use crate::whole::FsExt;

/// The questions this start still asks, in order.
fn asked(bench: &Bench) -> Vec<Question> {
    let setup = &bench.nav.setup;
    setup.asked.get(setup.at..).unwrap_or_default().to_vec()
}

#[test]
fn a_first_start_asks_each_offered_question() {
    let bench = Bench::new("questions-first", None);
    let offered: Vec<Question> = Question::ALL.into_iter().filter(|question| question.is_offered()).collect();
    assert_eq!(asked(&bench), offered);
}

#[test]
fn a_question_its_setting_settles_is_never_asked_and_stays_answered() {
    let settled = Settings { app_check: AppUpdates::Off, serves_with_lid_closed: false, ..Settings::default() };
    let bench = Bench::new("questions-settled", Some(&settled));
    let asked = asked(&bench);
    assert!(!asked.contains(&Question::AppCheck) && !asked.contains(&Question::Lid));
    // Turned on again later, the setting asks nothing.
    let saved = Settings::load(bench.app.sd.as_ref(), Formats::default()).settings;
    let later = Settings { app_check: AppUpdates::Install, serves_with_lid_closed: true, ..saved };
    assert!(!later.is_waiting(Question::AppCheck) && !later.is_waiting(Question::Lid));
}

#[test]
fn an_unreadable_settings_file_asks_nothing_and_is_kept() {
    let bench = Bench::unreadable("questions-unread");
    assert!(bench.app.is_settings_unread && asked(&bench).is_empty());
    assert_eq!(bench.app.sd.read_all(SETTINGS_FILE).unwrap().len(), 0x2_0000, "nothing saves over it");
}

/// A start on its first question, the guard's moment over.
fn asking(name: &str) -> Bench {
    let mut bench = Bench::new(name, None);
    assert_eq!(bench.nav.setup.question(), Some(Question::AppCheck));
    bench.nav.setup.since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    bench
}

#[test]
fn x_turns_the_setting_and_the_next_question_follows() {
    let before = Instant::now();
    let mut bench = Bench::new("questions-answer", None);
    assert_eq!(bench.nav.setup.question(), Some(Question::AppCheck));
    assert!(bench.nav.setup.since >= before, "the guard counts from the question");
    // However slow the test, the press comes at once.
    bench.nav.setup.since = Instant::now() + PATIENCE;
    bench.press(Key::X);
    assert_eq!(bench.nav.setup.question(), Some(Question::AppCheck), "the press that showed it answers nothing");
    bench.nav.setup.since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    bench.press(Key::X);
    assert_eq!(bench.app.state.settings().app_check, AppUpdates::Install);
    assert_ne!(bench.nav.setup.question(), Some(Question::AppCheck));
}

#[test]
fn each_key_of_the_update_question_sets_its_value() {
    for (key, updates) in [(Key::B, AppUpdates::Off), (Key::Y, AppUpdates::Download), (Key::X, AppUpdates::Install)] {
        let mut bench = asking(&format!("questions-updates-{updates:?}"));
        bench.press(key);
        assert_eq!(bench.app.state.settings().app_check, updates, "{key:?}");
        let saved = Settings::load(bench.app.sd.as_ref(), Formats::default()).settings;
        assert!(saved.answered.has(Question::AppCheck) && saved.app_check == updates);
    }
}

#[test]
fn the_update_answers_stack_in_the_lists_order() {
    let mut bench = asking("questions-updates-shown");
    let (top, bottom) = bench.screens();
    let ui::model::Bottom::Setup(answers) = bottom.body else { panic!("not the question") };
    let keys: Vec<Key> = answers.answers.iter().map(|answer| answer.key).collect();
    assert_eq!(keys, [Key::B, Key::Y, Key::X]);
    assert!(answers.answers.iter().all(|answer| answer.detail.is_empty()));
    assert!(top.hints.is_empty());
}

#[test]
fn only_the_update_question_answers_with_b() {
    assert!(super::answers_with_b(Question::AppCheck));
    assert!(!super::answers_with_b(Question::UndoSpace) && !super::answers_with_b(Question::Lid));
}
