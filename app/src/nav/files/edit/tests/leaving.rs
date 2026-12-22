//! Every way out; unsaved text asks first.

use ui::Label;
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::*;
use crate::language;
use crate::nav::Flow;
use crate::nav::files::edit::DISCARD;
use crate::nav::tests::{answer, at_cursor, confirm};

/// The Files list is back, its cursor on the file.
fn is_back_on_the_list(bench: &mut Bench) -> bool {
    let (top, bottom) = bench.screens();
    matches!(top.body, Top::Files(_)) && matches!(bottom.body, Bottom::FilePanel(_)) && at_cursor(bench) == NAME
}

/// Types a letter and leaves the file unsaved.
fn unsaved(name: &str) -> Bench {
    let mut bench = editing(name);
    tap_letter(&mut bench, 'q');
    bench
}

/// The question's title and its three answers.
fn save_question(bench: &mut Bench) -> (String, [String; 3]) {
    let prompt = prompt(bench);
    let name = |command: Option<&ui::model::Command>| command.map_or_default(|command| command.label.clone());
    (
        prompt.title.clone(),
        [name(prompt.confirm.as_ref()), name(prompt.alternative.as_ref()), name(Some(&prompt.cancel))],
    )
}

#[test]
fn b_with_nothing_unsaved_goes_back_to_the_list_at_once() {
    let mut bench = editing("leave-clean");
    bench.press(Key::B);
    assert!(!bench.nav.files.is_editing());
    assert!(is_back_on_the_list(&mut bench));
    assert_eq!(bench.nav.tab, Tab::Files);
}

#[test]
fn the_b_key_on_the_touch_screen_leaves_as_the_button_does() {
    let mut clean = editing("leave-touch-clean");
    clean.tap(Touch::Key(Key::B));
    assert!(is_back_on_the_list(&mut clean));
    let mut dirty = unsaved("leave-touch-dirty");
    dirty.tap(Touch::Key(Key::B));
    assert_eq!(save_question(&mut dirty).0, language::string(Label::PromptSaveChanges));
}

#[test]
fn b_with_unsaved_text_asks_and_each_answer_does_its_own_thing() {
    let mut bench = unsaved("leave-asks");
    bench.press(Key::B);
    let (title, answers) = save_question(&mut bench);
    assert_eq!(title, language::string(Label::PromptSaveChanges));
    let [save, discard, keep] =
        [Label::ButtonSave, Label::ButtonDiscard, Label::ButtonKeepEditing].map(language::string);
    assert_eq!(answers, [save, discard, keep]);
    let (_, name, lines) = asked(&mut bench);
    assert_eq!(name, NAME);
    assert_eq!(lines, [language::string(Label::PromptOldInUndo)]);
    // Keep editing.
    bench.press(Key::B);
    assert!(bench.nav.files.is_editing() && page(&mut bench).is_unsaved);
    assert!(bench.screens().1.prompt.is_none());
    // Discard.
    bench.press(Key::B);
    answer(&mut bench, DISCARD);
    assert!(is_back_on_the_list(&mut bench), "Discard goes back");
    assert_eq!(on_card(&bench, PATH), TEXT, "and writes nothing");
    // Save.
    open(&mut bench, NAME);
    tap_letter(&mut bench, 'z');
    bench.press(Key::B);
    confirm(&mut bench);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("z{TEXT}"));
    assert!(is_back_on_the_list(&mut bench), "Save then goes back");
}

#[test]
fn a_press_meant_for_the_text_never_discards_it() {
    let mut bench = unsaved("leave-habit");
    bench.press(Key::B);
    for key in [Key::X, Key::A, Key::L, Key::R, Key::Up, Key::Select] {
        answer(&mut bench, key);
        assert!(bench.nav.files.is_editing() && bench.nav.ask.is_some(), "{key:?} answered the question");
    }
}

#[test]
fn discard_waits_for_the_guard_as_save_does() {
    let mut bench = unsaved("leave-guard");
    bench.press(Key::B);
    bench.press(DISCARD);
    assert!(bench.nav.files.is_editing() && bench.nav.ask.is_some(), "the text is gone");
}

#[test]
fn a_failed_save_before_leaving_keeps_the_editor_open() {
    let mut bench = unsaved("leave-save-fails");
    bench.press(Key::B);
    bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    confirm(&mut bench);
    pump(&mut bench);
    assert!(bench.nav.files.is_editing() && page(&mut bench).is_unsaved);
    assert_eq!(bench.toast().as_deref(), Some("Not saved: no thread free"));
}

#[test]
fn a_changed_file_asks_again_before_the_save_that_leaves() {
    let mut bench = unsaved("leave-changed");
    bench.app.sd.write_all(PATH, b"other\n").unwrap();
    bench.press(Key::B);
    confirm(&mut bench);
    pump(&mut bench);
    assert!(bench.nav.files.is_editing(), "not gone while the file differs");
    let (title, ..) = asked(&mut bench);
    assert_eq!(title, language::string(Label::PromptReplaceChanged));
    confirm(&mut bench);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
    assert!(is_back_on_the_list(&mut bench), "the replace ends in the list");
}

#[test]
fn start_leaves_the_app_and_asks_first_when_text_is_unsaved() {
    let mut clean = editing("leave-start-clean");
    assert!(matches!(clean.press(Key::Start), Flow::Exit));
    let mut bench = unsaved("leave-start-dirty");
    assert!(matches!(bench.press(Key::Start), Flow::Stay));
    assert_eq!(save_question(&mut bench).0, language::string(Label::PromptSaveChanges));
    bench.press(Key::B);
    assert!(bench.nav.files.is_editing(), "Keep editing stays");
    bench.press(Key::Start);
    assert!(matches!(answer(&mut bench, DISCARD), Flow::Exit), "Discard leaves the app");
    assert_eq!(on_card(&bench, PATH), TEXT);
}

#[test]
fn start_then_save_leaves_the_app_once_the_file_is_written() {
    let mut bench = unsaved("leave-start-save");
    bench.press(Key::Start);
    confirm(&mut bench);
    assert!(!bench.nav.is_leaving(&bench.app), "the write has not ended");
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
    assert!(bench.nav.is_leaving(&bench.app), "the app leaves with the text safe");
    assert!(!bench.nav.is_leaving(&bench.app), "and asks once");
}

#[test]
fn start_then_a_failed_save_does_not_leave() {
    let mut bench = unsaved("leave-start-fails");
    bench.press(Key::Start);
    bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    confirm(&mut bench);
    pump(&mut bench);
    assert!(!bench.nav.is_leaving(&bench.app));
    assert!(bench.nav.files.is_editing());
}

#[test]
fn tabs_and_the_shoulders_stay_out_of_the_editor() {
    let mut bench = editing("leave-tabs");
    bench.press(Key::L);
    bench.press(Key::R);
    assert_eq!(bench.nav.tab, Tab::Files);
    assert!(bench.nav.files.is_editing());
    assert!(!bench.screens().0.has_tabs, "no tab row to touch");
    bench.tap(Touch::Tab(Tab::Home));
    assert!(bench.nav.files.is_editing(), "a stray tab touch changes nothing");
}

#[test]
fn b_while_the_file_is_still_read_goes_back() {
    let mut bench = listed("leave-reading");
    choose(&mut bench, NAME, Action::Edit);
    bench.press(Key::B);
    pump(&mut bench);
    assert!(!bench.nav.files.is_editing(), "the late read opened nothing");
    assert!(is_back_on_the_list(&mut bench));
}

/// Types `:` and the command, then A.
fn ex(bench: &mut Bench, command: &str) {
    tap_char(bench, ':');
    command.chars().for_each(|character| tap_char(bench, character));
    bench.press(Key::A);
}

#[test]
fn vim_quits_with_its_commands_and_asks_where_text_is_unsaved() {
    let mut bench = vim("leave-vim-q");
    assert!(bench.nav.files.session.as_ref().is_some_and(|session| session.vim.is_some()));
    ex(&mut bench, "q");
    assert_eq!(save_question(&mut bench).0, language::string(Label::PromptSaveChanges), ":q asks");
    bench.press(Key::B);
    ex(&mut bench, "q!");
    assert!(is_back_on_the_list(&mut bench), ":q! leaves");
    assert_eq!(on_card(&bench, PATH), TEXT);
}

#[test]
fn vim_writes_with_w_and_wq() {
    let mut bench = vim("leave-vim-w");
    ex(&mut bench, "w");
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
    assert!(bench.nav.files.is_editing());
    tap_char(&mut bench, 'i');
    tap_char(&mut bench, 'z');
    bench.press(Key::B);
    ex(&mut bench, "wq");
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("zq{TEXT}"));
    assert!(is_back_on_the_list(&mut bench), ":wq saves and leaves");
}

#[test]
fn vim_b_is_escape_until_normal_has_nothing_waiting() {
    let mut bench = vim("leave-vim-b");
    // Normal and idle: B closes, and asks.
    bench.press(Key::B);
    assert_eq!(save_question(&mut bench).0, language::string(Label::PromptSaveChanges));
    bench.press(Key::B);
    tap_char(&mut bench, 'i');
    bench.press(Key::B);
    assert!(bench.screens().1.prompt.is_none(), "in Insert B only returned to Normal");
    assert!(bench.nav.files.is_editing());
}
