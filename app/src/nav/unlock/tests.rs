//! NAND changes ask for keys once, guarded paths every time.

use std::time::{Duration, Instant};

use server::platform::Fs;

use super::*;
use crate::nav::files::edit::tests::{in_nand_at, press_keys, pump, shown_keys};
use crate::tests::Bench;

const FOLDER: &str = "/:ctrnand/title";
/// This console's own system saves.
const GUARDED: &str = "/:ctrnand/data/00000001/sysdata";

/// Starts making the folder `name` in `folder`.
fn make(bench: &mut Bench, folder: &str, name: &str) {
    let change = Change::NewFolder { path: paths::join(folder, name) };
    bench.nav.ask = bench.nav.files.after_warning(&bench.app, change);
    pump(bench);
}

fn is_there(bench: &Bench, folder: &str, name: &str) -> bool {
    bench.app.storages.stat(&paths::join(folder, name)).is_ok()
}

/// Waits for the worker that makes `name`; nothing asks more.
fn is_made(bench: &mut Bench, folder: &str, name: &str) {
    assert!(shown_keys(bench).is_none() && bench.nav.ask.is_none(), "still asking");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !is_there(bench, folder, name) {
        assert!(Instant::now() < deadline, "{name} was never made");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn asked(bench: &mut Bench) -> KeySequence {
    shown_keys(bench).expect("keys to press")
}

#[test]
fn the_first_change_asks_for_keys_and_the_next_ask_nothing_until_nand_access_goes_off() {
    let mut bench = in_nand_at("unlock-once", FOLDER);
    make(&mut bench, FOLDER, "a");
    let shown = asked(&mut bench);
    assert_eq!(shown.change, language::fill(Label::NandNewFolder, &["a"]));
    assert_eq!((shown.reason.as_str(), shown.tone), (language::text(Label::SequenceUnlocks), Tone::Warn));
    assert_eq!((shown.keys.len(), shown.done), (TWL_SYSTEM_KEYS, 0));
    assert!(!is_there(&bench, FOLDER, "a"));
    press_keys(&mut bench);
    is_made(&mut bench, FOLDER, "a");
    make(&mut bench, FOLDER, "b");
    is_made(&mut bench, FOLDER, "b");
    bench.app.state.edit_settings(|settings| settings.is_nand_on = false);
    bench.app.state.edit_settings(|settings| settings.is_nand_on = true);
    make(&mut bench, FOLDER, "c");
    assert_eq!(asked(&mut bench).reason, language::text(Label::SequenceUnlocks), "locked again");
}

#[test]
fn a_wrong_key_starts_over_and_b_leaves_nand_locked_and_unchanged() {
    let mut bench = in_nand_at("unlock-wrong", FOLDER);
    make(&mut bench, FOLDER, "a");
    let keys = asked(&mut bench).keys;
    let wrong = SEQUENCE_KEYS.into_iter().find(|key| *key != keys[1]).unwrap();
    bench.press(keys[0]);
    bench.press(wrong);
    let shown = asked(&mut bench);
    assert_eq!((shown.done, shown.is_wrong, shown.keys), (0, true, keys));
    bench.press(Key::B);
    pump(&mut bench);
    assert!(shown_keys(&mut bench).is_none() && bench.nav.ask.is_none());
    assert!(!bench.app.state.is_nand_unlocked() && !is_there(&bench, FOLDER, "a"));
}

#[test]
fn a_guarded_path_asks_its_own_keys_after_the_unlock_and_every_time() {
    let mut bench = in_nand_at("unlock-guarded", GUARDED);
    let own = language::text(Label::ProtectionConsoleUnique);
    make(&mut bench, GUARDED, "a");
    assert_eq!(asked(&mut bench).reason, language::text(Label::SequenceUnlocks));
    press_keys(&mut bench);
    let shown = asked(&mut bench);
    assert_eq!((shown.reason.as_str(), shown.tone, shown.keys.len(), shown.done), (own, Tone::Bad, 6, 0));
    assert!(bench.app.state.is_nand_unlocked() && !is_there(&bench, GUARDED, "a"));
    press_keys(&mut bench);
    is_made(&mut bench, GUARDED, "a");
    make(&mut bench, GUARDED, "b");
    assert_eq!(asked(&mut bench).reason, own, "its own keys alone");
}
