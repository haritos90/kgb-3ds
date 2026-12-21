use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::card::dirs;
use crate::config::{Settings, UndoSpace};
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::host::HostFs;
use crate::state::{Finished, Job, Kind, Reach, Subject};
use crate::undo;

const FILE: &str = "luma/config.ini";
/// Luma3DS reads at most this much of the file.
const LUMA_READS: usize = 0x2000 + 0x400 - 1;
const OLD: &[u8] = b"[meta]\r\nunknown = keep\r\n[boot]\r\nenable_game_patching = 0 ; mods\r\n[other]\r\nkey:value";

fn card(name: &str, bytes: &[u8]) -> (PathBuf, HostFs, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/patching-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("luma")).unwrap();
    std::fs::write(root.join(FILE), bytes).unwrap();
    (root.clone(), HostFs::new(root).unwrap(), State::new(Settings::default()))
}

fn config(root: &Path) -> Vec<u8> {
    std::fs::read(root.join(FILE)).unwrap()
}

/// `template` with `?` made `value`, and that byte's place.
fn filled(template: &[u8], value: u8) -> (Vec<u8>, usize) {
    let at = template.iter().position(|byte| *byte == b'?').unwrap();
    let mut bytes = template.to_vec();
    bytes[at] = value;
    (bytes, at)
}

/// Where `old` and `new` differ, with the new bytes.
fn differences(old: &[u8], new: &[u8]) -> Vec<(usize, u8)> {
    assert_eq!(old.len(), new.len(), "the length changed");
    old.iter().zip(new).enumerate().filter(|(_, (old, new))| old != new).map(|(at, (_, new))| (at, *new)).collect()
}

fn nothing_left_beside(root: &Path) {
    let names = std::fs::read_dir(root.join("luma")).unwrap().map(|entry| entry.unwrap().file_name());
    assert_eq!(names.collect::<Vec<_>>(), ["config.ini"]);
}

fn state_line(state: &State) -> String {
    let text = |line: &crate::state::Line| line.text(lang::Language::DEFAULT.locale());
    state.with_log_since(0, |mut fresh| fresh.lines.next_back().map_or_default(text))
}

#[test]
fn exactly_the_value_byte_changes_whatever_the_layout() {
    let forms: [&[u8]; 9] = [
        b"[boot]\nenable_game_patching = ?\n",
        b"[boot]\r\n\tenable_game_patching\t:\t?\t; inline\r\n",
        b"[other]\nenable_game_patching = 1\n[boot]\nenable_game_patching=?",
        b"\xef\xbb\xbf# note\n[boot] ; settings\nenable_game_patching : ? ; note\nunknown = x",
        b"[boot]\n;enable_game_patching = 1\n#enable_game_patching = 1\nenable_game_patching = ? ;x",
        b"[meta]\nconfig_version_major = 3\n[boot]\nautoboot_emunand = 0\nenable_game_patching = ?\nsplash = off\n[misc]\n",
        b"[boot]\nenable_game_patching = ?\r\nunknown = x\nmixed = y\r\nlines = z\n",
        b"[boot]\n  enable_game_patching   =   ?   \n",
        b"[boot]\nA = 1\n[boot]\nenable_game_patching = ?\n[boot]\nB = 2\n",
    ];
    for (n, template) in forms.into_iter().enumerate() {
        for (from, to) in [(b'0', b'1'), (b'1', b'0')] {
            let (old, at) = filled(template, from);
            let (root, fs, state) = card(&format!("layout-{n}-{}", to as char), &old);
            let before = read(&fs, Some(true));
            assert_eq!(before.is_on(), Some(from == b'1'), "{n}");
            let written = set(&fs, &state, &before, to == b'1').unwrap();
            assert_eq!(written.is_on(), Some(to == b'1'), "{n}");
            assert_eq!(differences(&old, &config(&root)), [(at, to)], "{n}: {}", String::from_utf8_lossy(&old));
        }
    }
}

#[test]
fn asking_for_the_value_already_saved_changes_no_byte() {
    let (old, _) = filled(b"[boot]\nenable_game_patching = ?\n", b'1');
    let (root, fs, state) = card("same", &old);
    let written = set(&fs, &state, &read(&fs, Some(true)), true).unwrap();
    assert_eq!(written.is_on(), Some(true));
    assert_eq!(config(&root), old);
}

#[test]
fn turning_on_then_off_gives_back_the_first_file() {
    let (root, fs, state) = card("round-trip", OLD);
    let on = set(&fs, &state, &read(&fs, Some(true)), true).unwrap();
    assert_ne!(config(&root), OLD);
    set(&fs, &state, &on, false).unwrap();
    assert_eq!(config(&root), OLD);
}

#[test]
fn a_commented_key_is_never_the_one_changed() {
    let only_comments = b"[boot]\n;enable_game_patching = 1\n#enable_game_patching = 1\nother = 1\n";
    let (_, fs, _) = card("comments", only_comments);
    assert_eq!(read(&fs, Some(true)).refusal(), Some(Refusal::MissingKey));
}

#[test]
fn every_bad_shape_is_refused_for_its_own_cause_and_nothing_is_written() {
    let cases: [(&str, &[u8], Refusal); 16] = [
        ("empty", b"", Refusal::EmptyFile),
        ("nul", b"[boot]\nenable_game_patching = 0\0\n", Refusal::Nul),
        ("section", b"[other]\nenable_game_patching = 0\n", Refusal::MissingSection),
        ("key", b"[boot]\nother = 0\n[other]\nenable_game_patching = 0\n", Refusal::MissingKey),
        ("twice", b"[boot]\nenable_game_patching = 0\nenable_game_patching = 1\n", Refusal::DuplicateKey),
        (
            "twice-sections",
            b"[boot]\nenable_game_patching = 0\n[boot]\nenable_game_patching:1\n",
            Refusal::DuplicateKey,
        ),
        ("value-two", b"[boot]\nenable_game_patching = 2\n", Refusal::InvalidValue),
        ("value-long", b"[boot]\nenable_game_patching = 01\n", Refusal::InvalidValue),
        ("value-word", b"[boot]\nenable_game_patching = on\n", Refusal::InvalidValue),
        ("value-none", b"[boot]\nenable_game_patching = \n", Refusal::InvalidValue),
        ("key-cut", b"[boot]\nenable_game_patching\n", Refusal::Malformed),
        ("separator-cut", b"[boot]\nenable_game_patching ; no value\n", Refusal::Malformed),
        ("not-utf8", b"[boot]\nenable_game_patching = 0\xff\n", Refusal::Unreadable(Failure::InvalidData)),
        (
            "not-utf8-comment",
            b"; note \xe9\n[boot]\nenable_game_patching = 0\n",
            Refusal::Unreadable(Failure::InvalidData),
        ),
        ("indented-after-a-name", b"[boot]\nother = 1\n  enable_game_patching = 0\n", Refusal::Malformed),
        ("lone-return", b"[boot]\renable_game_patching = 0\n", Refusal::Malformed),
    ];
    for (name, bytes, refusal) in cases {
        let (root, fs, state) = card(name, bytes);
        let found = read(&fs, Some(true));
        assert_eq!((found.is_on(), found.refusal()), (None, Some(refusal)), "{name}");
        assert_eq!(set(&fs, &state, &found, true), Err(SetError::Refused(refusal)), "{name}");
        assert_eq!(config(&root), bytes, "{name}");
        nothing_left_beside(&root);
        assert!(!root.join(dirs::UNDO.trim_start_matches('/')).exists(), "{name}");
    }
    assert_eq!(Refusal::Unreadable(Failure::InvalidData).cause(), Failure::InvalidData.message_label());
}

#[test]
fn a_missing_file_is_refused_and_never_made() {
    let (root, fs, state) = card("missing", OLD);
    std::fs::remove_file(root.join(FILE)).unwrap();
    let found = read(&fs, Some(true));
    assert_eq!(found.refusal(), Some(Refusal::MissingFile));
    assert_eq!(set(&fs, &state, &found, true), Err(SetError::Refused(Refusal::MissingFile)));
    assert!(!root.join(FILE).exists());
}

/// A file of `total` bytes: the setting, then comment lines.
fn padded(total: usize) -> Vec<u8> {
    let mut bytes = b"[boot]\nenable_game_patching = 0\n".to_vec();
    while bytes.len() < total {
        let room = (total - bytes.len()).min(100);
        match room {
            1 => bytes.push(b'\n'),
            _ => bytes.extend([b"#".as_slice(), &vec![b'x'; room - 2], b"\n"].concat()),
        }
    }
    bytes
}

#[test]
fn a_file_is_read_up_to_what_luma_reads_and_no_further() {
    let (_, fs, _) = card("bound-fits", &padded(LUMA_READS));
    assert_eq!(read(&fs, Some(true)).is_on(), Some(false));
    let (root, fs, state) = card("bound-over", &padded(LUMA_READS + 1));
    let found = read(&fs, Some(true));
    assert_eq!(found.refusal(), Some(Refusal::Unreadable(Failure::TooLarge)));
    assert!(set(&fs, &state, &found, true).is_err());
    assert_eq!(config(&root).len(), LUMA_READS + 1);
}

#[test]
fn settings_kept_elsewhere_or_unknown_are_never_looked_for_on_the_card() {
    let (_, inner, state) = card("storage", OLD);
    let fs = Snag { inner, state, at: Box::new(|_| Some(Act::Fail)) };
    for (uses_sd, refusal) in [(None, Refusal::LocationUnknown), (Some(false), Refusal::InternalMemory)] {
        let found = read(&fs, uses_sd);
        assert_eq!((found.is_on(), found.refusal()), (None, Some(refusal)));
    }
    let denied = Failure::of_io(&io::ErrorKind::PermissionDenied.into());
    assert_eq!(read(&fs, Some(true)).refusal(), Some(Refusal::Unreadable(denied)));
}

#[test]
fn a_file_changed_after_it_was_read_is_refused_whatever_the_change() {
    let at = OLD.windows(17).position(|text| text == b"game_patching = 0").unwrap() + 16;
    let turned = [&OLD[..at], b"1", &OLD[at + 1..]].concat();
    let swapped = OLD.iter().map(|byte| if *byte == b'k' { b'K' } else { *byte }).collect::<Vec<_>>();
    let changes = [("turned", turned), ("same-size", swapped), ("longer", [OLD, b"\r\nmore = 1"].concat())];
    for (name, bytes) in changes {
        let (root, fs, state) = card(&format!("changed-{name}"), OLD);
        let before = read(&fs, Some(true));
        std::fs::write(root.join(FILE), &bytes).unwrap();
        assert_eq!(set(&fs, &state, &before, true), Err(SetError::Refused(Refusal::Changed)), "{name}");
        assert_eq!(config(&root), bytes, "{name}");
        nothing_left_beside(&root);
    }
}

#[test]
fn a_file_changed_between_the_last_look_and_the_save_is_refused() {
    let (root, inner, state) = card("late", OLD);
    let before = read(&inner, Some(true));
    let (looks, path) = (AtomicUsize::new(0), root.join(FILE));
    let at: Moment = Box::new(move |op| {
        // The second look at the file is the save's own.
        if op == Op::Stat(CONFIG_PATH) && looks.fetch_add(1, Ordering::SeqCst) == 1 {
            std::fs::write(&path, b"[boot]\nenable_game_patching = 1\n; another writer\n").unwrap();
        }
        None
    });
    let fs = Snag { inner, state: state.clone(), at };
    assert_eq!(set(&fs, &state, &before, true), Err(SetError::Refused(Refusal::Changed)));
    assert_eq!(config(&root), b"[boot]\nenable_game_patching = 1\n; another writer\n");
    nothing_left_beside(&root);
}

#[test]
fn a_same_size_same_time_write_between_open_and_save_is_refused() {
    let before_bytes = b"[boot]\r\nautoboot_emunand = 0\r\nenable_game_patching = 0\r\n";
    let concurrent = b"[boot]\r\nautoboot_emunand = 1\r\nenable_game_patching = 0\r\n";
    assert_eq!(before_bytes.len(), concurrent.len());
    let (root, inner, state) = card("same-size-same-time", before_bytes);
    let before = read(&inner, Some(true));
    let (looks, path) = (AtomicUsize::new(0), root.join(FILE));
    let at: Moment = Box::new(move |op| {
        // The second look is inside the save.
        if op == Op::Stat(CONFIG_PATH) && looks.fetch_add(1, Ordering::SeqCst) == 1 {
            let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
            std::fs::write(&path, concurrent).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(mtime).unwrap();
        }
        None
    });
    let fs = Snag { inner, state: state.clone(), at };
    assert_eq!(set(&fs, &state, &before, true), Err(SetError::Refused(Refusal::Changed)));
    assert_eq!(config(&root), concurrent);
    nothing_left_beside(&root);
}

#[test]
fn a_file_gone_after_it_was_read_is_a_cause_and_is_not_made() {
    let (root, fs, state) = card("gone", OLD);
    let before = read(&fs, Some(true));
    std::fs::remove_file(root.join(FILE)).unwrap();
    let outcome = set(&fs, &state, &before, true);
    assert!(matches!(&outcome, Err(SetError::Failed(fault)) if fault.failure == Failure::NotFound), "{outcome:?}");
    assert!(!root.join(FILE).exists());
}

fn failing(at: impl Fn(Op) -> bool + Send + Sync + 'static) -> Moment {
    Box::new(move |op| at(op).then_some(Act::Fail))
}

#[test]
fn a_step_that_fails_leaves_the_file_whole_and_nothing_beside_it() {
    let (part, landing) = (card::part_path(CONFIG_PATH), card::part_path(CONFIG_PATH));
    let steps: [(&str, Moment); 3] = [
        ("part-made", failing(move |op| op == Op::Create(&part))),
        ("old-moved-away", failing(|op| matches!(op, Op::Rename(CONFIG_PATH, _)))),
        ("part-landed", failing(move |op| matches!(op, Op::Rename(from, CONFIG_PATH) if from == landing))),
    ];
    for (name, at) in steps {
        let (root, inner, state) = card(&format!("step-{name}"), OLD);
        let before = read(&inner, Some(true));
        let fs = Snag { inner, state: state.clone(), at };
        let outcome = set(&fs, &state, &before, true);
        assert!(matches!(outcome, Err(SetError::Failed(_))), "{name}: {outcome:?}");
        assert_eq!(config(&root), OLD, "{name}");
        nothing_left_beside(&root);
    }
}

#[test]
fn the_new_file_is_read_again_and_undo_puts_the_old_one_back() {
    let (root, fs, state) = card("undo", OLD);
    let written = set(&fs, &state, &read(&fs, Some(true)), true).unwrap();
    assert_eq!(written, read(&fs, Some(true)));
    assert_eq!(written.is_on(), Some(true));
    assert_eq!(differences(OLD, &config(&root)).len(), 1);
    assert_eq!(state_line(&state), format!("SAVE {CONFIG_PATH}"));
    let entries = undo::entries(&fs, &state).unwrap();
    assert_eq!(entries.len(), 1);
    let kept = root.join(&entries[0].stored(&entries[0].items[0])[1..]);
    assert_eq!(std::fs::read(kept).unwrap(), OLD);
    let Some(Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    assert_eq!((done.job.kind, done.undo), (Kind::Replace, Some(entries[0].id)));
    undo::restore(&fs, &state, entries[0].id).unwrap();
    assert_eq!(config(&root), OLD);
    assert_eq!(read(&fs, Some(true)).is_on(), Some(false));
}

#[test]
fn without_undo_space_one_byte_still_changes_and_nothing_is_kept() {
    let (root, fs, state) = card("unkept", OLD);
    state.set_settings(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    set(&fs, &state, &read(&fs, Some(true)), true).unwrap();
    assert_eq!(differences(OLD, &config(&root)).len(), 1);
    assert!(!root.join(dirs::UNDO.trim_start_matches('/')).exists());
}

#[test]
fn a_job_on_the_folder_holds_the_change_back() {
    let (root, fs, state) = card("busy", OLD);
    let before = read(&fs, Some(true));
    let _running = state.begin(Job::new(Kind::Replace, Subject::Path("/luma".into())), 0, Reach::Anywhere);
    assert_eq!(set(&fs, &state, &before, true), Err(SetError::Failed(Failure::TransfersRunning.into())));
    assert_eq!(config(&root), OLD);
}

#[test]
fn an_undo_space_that_cannot_take_the_old_file_does_not_stop_the_change() {
    let in_undo = |path: &str| path.starts_with(dirs::UNDO);
    let at = failing(move |op| match op {
        Op::Create(path) | Op::Remove(path) => in_undo(path),
        Op::Rename(_, to) => in_undo(to),
        _ => false,
    });
    let (root, inner, state) = card("undo-full", OLD);
    let before = read(&inner, Some(true));
    let fs = Snag { inner, state: state.clone(), at };
    let written = set(&fs, &state, &before, true).unwrap();
    assert_eq!(written.is_on(), Some(true));
    assert_eq!(differences(OLD, &config(&root)).len(), 1);
    assert!(undo::entries(&fs.inner, &state).unwrap().is_empty());
}
