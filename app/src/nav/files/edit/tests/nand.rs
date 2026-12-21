//! NAND saves ask for keys; other changes keep the PIN.

use server::storage::protected::TWL_SYSTEM_KEYS;
use ui::Label;
use ui::model::{Bottom, Key, KeySequence, SEQUENCE_KEYS, Tone, Unlock};

use super::warning::{in_memory, in_memory_at, in_nand_at};
use super::*;
use crate::language;
use crate::nav::tests::confirm;

pub(super) const PIN: &str = "135790";
/// A folder of this console's own system saves.
const GUARDED: &str = "/:ctrnand/data/00000001/sysdata";

/// The keys shown on the touch screen, if any.
pub(in crate::nav) fn shown_keys(bench: &mut Bench) -> Option<KeySequence> {
    match bench.screens().1.body {
        Bottom::Unlock(Unlock::Sequence(sequence)) => Some(sequence),
        _ => None,
    }
}

/// Whether the PIN pad shows.
fn has_pad(bench: &mut Bench) -> bool {
    matches!(bench.screens().1.body, Bottom::Unlock(Unlock::Pin(_)))
}

/// Presses every key shown, in order.
pub(super) fn press_keys(bench: &mut Bench) {
    let shown = shown_keys(bench).expect("keys to press");
    for key in shown.keys {
        bench.press(key);
    }
}

/// `NOTE` opened past its question, `typed` typed.
fn typed_in(mut bench: Bench, typed: &str) -> Bench {
    open(&mut bench, NOTE);
    confirm(&mut bench);
    pump(&mut bench);
    type_by_touch(&mut bench, typed);
    bench
}

/// Saves with Y; what the save waits for shows.
fn save(bench: &mut Bench) {
    bench.press(Key::Y);
    pump(bench);
}

#[test]
fn a_locked_save_shows_keys_naming_the_file_and_its_storage_not_the_pin() {
    let mut bench = typed_in(in_nand("keys-shown"), "q");
    save(&mut bench);
    assert!(!has_pad(&mut bench), "no PIN");
    let shown = shown_keys(&mut bench).expect("keys to press");
    assert_eq!(shown.change, language::fill(Label::NandSaveEdit, &[NOTE]));
    assert_eq!((shown.reason.as_str(), shown.tone), (language::text(Label::StorageCtrNand), Tone::Warn));
    assert_eq!((shown.keys.len(), shown.done), (TWL_SYSTEM_KEYS, 0));
    assert!(bench.nav.files.is_editing() && page(&mut bench).is_unsaved, "nothing written yet");
    assert_eq!(in_memory(&bench), TEXT);
}

#[test]
fn the_keys_let_one_save_through_and_nand_stays_locked() {
    let mut bench = typed_in(in_nand("keys-once"), "q");
    save(&mut bench);
    press_keys(&mut bench);
    pump(&mut bench);
    assert!(shown_keys(&mut bench).is_none() && bench.nav.ask.is_none(), "through");
    assert_eq!(in_memory(&bench), format!("q{TEXT}"));
    assert!(!page(&mut bench).is_unsaved);
    assert!(!bench.app.state.is_nand_unlocked(), "the keys unlock nothing");
    tap_letter(&mut bench, 'z');
    save(&mut bench);
    assert!(shown_keys(&mut bench).is_some(), "the next save asks again");
    press_keys(&mut bench);
    pump(&mut bench);
    assert_eq!(in_memory(&bench), format!("qz{TEXT}"));
    bench.press(Key::B);
    assert!(!bench.nav.files.is_editing());
    choose(&mut bench, NOTE, Action::Delete);
    confirm(&mut bench);
    assert!(has_pad(&mut bench), "a delete still asks for the PIN");
}

#[test]
fn a_wrong_key_starts_over_and_b_keeps_the_text_unsaved() {
    let mut bench = typed_in(in_nand("keys-b"), "q");
    save(&mut bench);
    let keys = shown_keys(&mut bench).expect("keys to press").keys;
    let wrong = SEQUENCE_KEYS.into_iter().find(|key| *key != keys[1]).unwrap();
    bench.press(keys[0]);
    assert_eq!(shown_keys(&mut bench).map(|shown| shown.done), Some(1));
    bench.press(wrong);
    let shown = shown_keys(&mut bench).expect("still asking");
    assert_eq!((shown.done, shown.is_wrong), (0, true));
    bench.press(Key::B);
    assert!(shown_keys(&mut bench).is_none() && bench.nav.ask.is_none());
    assert!(bench.nav.files.is_editing() && page(&mut bench).is_unsaved, "the text stays");
    assert_eq!(text(&bench), format!("q{TEXT}"));
    assert_eq!(in_memory(&bench), TEXT, "nothing was written");
}

#[test]
fn a_guarded_file_asks_its_own_keys_once() {
    let mut bench = typed_in(in_nand_at("keys-guarded", GUARDED), "q");
    save(&mut bench);
    assert!(!has_pad(&mut bench), "no PIN before the keys");
    let shown = shown_keys(&mut bench).expect("keys to press");
    let unique = language::text(Label::ProtectionConsoleUnique);
    assert_eq!((shown.reason.as_str(), shown.tone, shown.keys.len()), (unique, Tone::Bad, 6));
    press_keys(&mut bench);
    pump(&mut bench);
    assert!(shown_keys(&mut bench).is_none() && !has_pad(&mut bench), "one sequence, nothing after");
    assert_eq!(in_memory_at(&bench, GUARDED), format!("q{TEXT}"));
    assert!(!bench.app.state.is_nand_unlocked());
}

#[test]
fn an_unlocked_session_saves_an_unguarded_file_without_keys() {
    let bench = in_nand("keys-unlocked");
    assert!(bench.app.state.unlock_nand(PIN));
    let mut bench = typed_in(bench, "q");
    save(&mut bench);
    assert!(shown_keys(&mut bench).is_none() && !has_pad(&mut bench) && bench.nav.ask.is_none());
    assert_eq!(in_memory(&bench), format!("q{TEXT}"));
}

#[test]
fn leaving_with_unsaved_nand_text_says_nand_has_no_undo() {
    let mut bench = typed_in(in_nand("keys-leave"), "q");
    bench.press(Key::B);
    let (title, name, lines) = asked(&mut bench);
    assert_eq!((title.as_str(), name.as_str()), (&*language::string(Label::PromptSaveChanges), NOTE));
    assert_eq!(lines, [language::string(Label::PromptNandNoUndo)]);
    confirm(&mut bench);
    assert!(shown_keys(&mut bench).is_some(), "Save goes on to the keys");
}
