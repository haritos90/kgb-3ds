//! Save writes the card's way, keeps the old version.

use ui::Label;
use ui::model::Key;

use super::*;
use crate::language;
use crate::nav::tests::confirm;

/// What the toast raised last says.
fn said(bench: &Bench) -> String {
    bench.toast().expect("a toast")
}

#[test]
fn save_writes_the_text_keeps_the_old_one_and_undo_brings_it_back() {
    let mut bench = editing("save-undo");
    type_by_touch(&mut bench, "qz");
    bench.press(Key::Y);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("qz{TEXT}"));
    assert!(!page(&mut bench).is_unsaved, "the saved text is the file");
    assert!(!keyboard(&mut bench).can_save);
    assert_eq!(said(&bench), language::string(Label::ToastSaved));
    assert_eq!(bench.logged(), format!("SAVE {PATH}"));
    bench.press(Key::B);
    assert!(!bench.nav.files.is_editing(), "nothing unsaved: B leaves at once");
    choose(&mut bench, NAME, Action::Undo);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), TEXT, "Undo brought the old version back");
}

#[test]
fn saving_what_is_already_saved_writes_nothing() {
    let mut bench = editing("save-nothing");
    bench.press(Key::Y);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), TEXT);
    assert!(bench.toast().is_none());
}

#[test]
fn text_typed_while_a_save_runs_stays_unsaved() {
    let mut bench = editing("save-typing");
    tap_letter(&mut bench, 'q');
    bench.press(Key::Y);
    tap_letter(&mut bench, 'z');
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"), "the file holds what was saved");
    assert_eq!(text(&bench), format!("qz{TEXT}"));
    assert!(page(&mut bench).is_unsaved, "the later key is not on the card");
    bench.press(Key::Y);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("qz{TEXT}"));
    assert!(!page(&mut bench).is_unsaved);
}

#[test]
fn a_save_with_no_thread_free_says_so_and_keeps_the_text() {
    let mut bench = editing("save-no-thread");
    tap_letter(&mut bench, 'q');
    bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    bench.press(Key::Y);
    pump(&mut bench);
    assert_eq!(said(&bench), "Not saved: no thread free");
    assert_eq!(on_card(&bench, PATH), TEXT);
    assert!(page(&mut bench).is_unsaved);
    assert!(bench.nav.files.is_editing());
}

#[test]
fn a_file_changed_on_the_card_asks_before_it_is_replaced() {
    let mut bench = editing("save-changed");
    tap_letter(&mut bench, 'q');
    let other = format!("{TEXT}other = 1\n");
    bench.app.sd.write_all(PATH, other.as_bytes()).unwrap();
    bench.press(Key::Y);
    pump(&mut bench);
    let (title, name, lines) = asked(&mut bench);
    assert_eq!((title.as_str(), name.as_str()), (&*language::string(Label::PromptReplaceChanged), NAME));
    assert!(lines.contains(&language::string(Label::PromptOtherInUndo)), "{lines:?}");
    assert_eq!(on_card(&bench, PATH), other, "nothing was written yet");
    bench.press(Key::B);
    assert!(bench.nav.files.is_editing() && page(&mut bench).is_unsaved, "Keep editing keeps the text");
    assert_eq!(on_card(&bench, PATH), other);
    bench.press(Key::Y);
    pump(&mut bench);
    confirm(&mut bench);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"), "Replace wrote the text");
    assert!(!page(&mut bench).is_unsaved);
    assert_eq!(said(&bench), language::string(Label::ToastSaved));
    bench.press(Key::B);
    choose(&mut bench, NAME, Action::Undo);
    pump(&mut bench);
    assert_eq!(on_card(&bench, PATH), other, "the other version is in the undo space");
}

#[test]
fn a_file_deleted_meanwhile_is_not_made_again() {
    let mut bench = editing("save-gone");
    tap_letter(&mut bench, 'q');
    bench.app.sd.remove_file(PATH).unwrap();
    bench.press(Key::Y);
    pump(&mut bench);
    assert!(said(&bench).starts_with("Not saved: "));
    assert!(bench.app.sd.stat(PATH).is_err(), "no file appeared");
    assert!(bench.nav.files.is_editing() && page(&mut bench).is_unsaved, "the text stays");
}
