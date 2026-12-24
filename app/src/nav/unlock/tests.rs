//! Keys unlock NAND changes for a while, never guarded paths.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::platform::Fs;
use server::storage::OnClash;
use server::storage::joined::Storages;

use super::*;
use crate::nav::files::edit::tests::{in_nand_at, press_keys, pump, shown_keys, unlocks};
use crate::tests::{Bench, SlowFs};
use crate::whole::FsExt;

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

fn wait_until(done: impl Fn() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Waits for the worker that makes `name`; nothing asks more.
fn is_made(bench: &mut Bench, folder: &str, name: &str) {
    assert!(shown_keys(bench).is_none() && bench.nav.ask.is_none(), "still asking");
    wait_until(|| is_there(bench, folder, name), "never made");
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
    assert_eq!((shown.reason.as_str(), shown.tone), (unlocks().as_str(), Tone::Warn));
    assert_eq!((shown.keys.len(), shown.done), (TWL_SYSTEM_KEYS, 0));
    assert!(!is_there(&bench, FOLDER, "a"));
    press_keys(&mut bench);
    is_made(&mut bench, FOLDER, "a");
    make(&mut bench, FOLDER, "b");
    is_made(&mut bench, FOLDER, "b");
    bench.app.state.edit_settings(|settings| settings.is_nand_on = false);
    bench.app.state.edit_settings(|settings| settings.is_nand_on = true);
    make(&mut bench, FOLDER, "c");
    assert_eq!(asked(&mut bench).reason, unlocks(), "locked again");
}

#[test]
fn once_the_keys_time_is_over_work_begun_finishes_and_the_next_change_asks_again() {
    let mut bench = in_nand_at("unlock-over", FOLDER);
    let names = ["a", "b"];
    bench.app.sd.mkdirs("/from").unwrap();
    for name in names {
        bench.app.sd.write_all(&paths::join("/from", name), b"data").unwrap();
    }
    let slow = SlowFs::new(Arc::new(bench.app.storages.with_nand_writes()));
    bench.app.storages = Arc::new(Storages::new(bench.app.sd.clone()).with_nand(Some(slow.clone()), None));
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    slow.write_gate.close();
    let sources = names.map(|name| paths::join("/from", name)).to_vec();
    let copy = Change::Copy { sources, target: FOLDER.into(), on_clash: OnClash::Fail };
    bench.nav.ask = bench.nav.files.after_warning(&bench.app, copy);
    press_keys(&mut bench);
    wait_until(|| slow.write_gate.calls() == 1, "the copy never began");
    // As if the keys had been pressed that long ago.
    bench.app.state.unlock_nand(Instant::now().checked_sub(NAND_UNLOCK).unwrap());
    make(&mut bench, FOLDER, "c");
    assert_eq!(asked(&mut bench).reason, unlocks(), "asks again");
    slow.write_gate.release();
    wait_until(|| names.iter().all(|name| is_there(&bench, FOLDER, name)), "the copy never finished");
    press_keys(&mut bench);
    is_made(&mut bench, FOLDER, "c");
    make(&mut bench, FOLDER, "d");
    is_made(&mut bench, FOLDER, "d");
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
    assert!(!bench.app.state.is_nand_unlocked(Instant::now()) && !is_there(&bench, FOLDER, "a"));
}

#[test]
fn a_guarded_path_asks_its_own_keys_after_the_unlock_and_every_time() {
    let mut bench = in_nand_at("unlock-guarded", GUARDED);
    let own = language::text(Label::ProtectionConsoleUnique);
    make(&mut bench, GUARDED, "a");
    assert_eq!(asked(&mut bench).reason, unlocks());
    press_keys(&mut bench);
    let shown = asked(&mut bench);
    assert_eq!((shown.reason.as_str(), shown.tone, shown.keys.len(), shown.done), (own, Tone::Bad, 6, 0));
    assert!(bench.app.state.is_nand_unlocked(Instant::now()) && !is_there(&bench, GUARDED, "a"));
    press_keys(&mut bench);
    is_made(&mut bench, GUARDED, "a");
    make(&mut bench, GUARDED, "b");
    assert_eq!(asked(&mut bench).reason, own, "its own keys alone");
}

#[test]
fn waking_closes_an_open_keys_prompt_and_its_change_never_runs() {
    for (folder, is_unlocked) in [(FOLDER, false), (GUARDED, false), (GUARDED, true)] {
        let mut bench = in_nand_at("unlock-woken", folder);
        if is_unlocked {
            bench.app.state.unlock_nand(Instant::now());
        }
        make(&mut bench, folder, "a");
        let keys = asked(&mut bench).keys;
        bench.press(keys[0]);
        bench.nav.woke(&bench.app, Instant::now());
        assert!(shown_keys(&mut bench).is_none() && bench.nav.ask.is_none());
        keys[1..].iter().for_each(|key| _ = bench.press(*key));
        pump(&mut bench);
        assert!(!bench.app.state.is_nand_unlocked(Instant::now()) && !is_there(&bench, folder, "a"));
    }
}

mod waiting;
