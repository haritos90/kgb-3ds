//! Start-up cleanup of leftover SD replace set-asides.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::card::{self, Wrap, dirs, read_capped};
use crate::config::{Settings, UndoSpace};
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::files::{Job, begin as begin_files, run_as};
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::{Finished, Job as StateJob, JobEnd, Kind, Reach, Subject};
use crate::storage::joined::Storages;
use crate::storage::{ASIDES_FILE, OnClash, PLAYS_FILE, SETTINGS_FILE};

mod races;

fn card(name: &str) -> (PathBuf, HostFs, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/asides-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    let fs = HostFs::new(&root).unwrap();
    card::ensure_dirs(&fs, dirs::APP).unwrap();
    let state = State::new(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    (root, fs, state)
}

fn write_file(fs: &dyn Fs, path: &str, bytes: &[u8]) {
    card::ensure_dirs(fs, paths::parent(path)).unwrap();
    let mut file = fs.create(path, Some(bytes.len() as u64)).unwrap();
    file.write(bytes).unwrap();
    file.finish().unwrap();
}

fn logged(state: &State, start: &str) -> bool {
    state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|line| line.text(lang::Language::DEFAULT.locale()).starts_with(start))
    })
}

#[test]
fn a_leftover_aside_beside_a_landed_target_is_cleaned_at_start() {
    let (root, inner, state) = card("landed");
    write_file(&inner, "/save.sav", b"new");
    write_file(&inner, "/dest/save.sav", b"old");
    write_file(&inner, "/game/data.bin", b"new data");
    write_file(&inner, "/dest/game/old.bin", b"old data");
    write_file(&inner, "/dest/game/nested/more.bin", b"more old");
    let fail_drop: Moment =
        Box::new(|op| matches!(op, Op::Remove(path) if path.contains(".kgb-old")).then_some(Act::Fail));
    let snag = Snag { inner, state: state.clone(), at: fail_drop };
    for source in ["/save.sav", "/game"] {
        let sources = vec![source.to_string()];
        let active = begin_files(&state, Job::Copy, &sources, Reach::Anywhere);
        run_as(active, &snag, &state, Job::Copy, &sources, "/dest", OnClash::Replace);
    }
    assert!(root.join("dest/.save.sav.kgb-old").exists());
    assert!(root.join("dest/.game.kgb-old/nested/more.bin").exists());
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"new");
    assert_eq!(std::fs::read(root.join("dest/game/data.bin")).unwrap(), b"new data");

    // Next start cleans both leftover asides while counting as writing.
    let next = State::new(Settings::default());
    let saw_writing = Arc::new(AtomicBool::new(false));
    let writing_flag = saw_writing.clone();
    let watched = next.clone();
    let watch: Moment = Box::new(move |op| {
        if matches!(op, Op::Remove(path) if path.starts_with("/dest/.game.kgb-old/")) && watched.is_writing() {
            writing_flag.store(true, Ordering::Relaxed);
        }
        None
    });
    let fs = Snag { inner: snag.inner, state: next.clone(), at: watch };
    sweep(&fs, &next);

    assert!(saw_writing.load(Ordering::Relaxed));
    assert!(!next.is_writing() && next.transfers().is_empty());
    assert!(!root.join("dest/.save.sav.kgb-old").exists());
    assert!(!root.join("dest/.game.kgb-old").exists());
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"new");
    assert_eq!(std::fs::read(root.join("dest/game/data.bin")).unwrap(), b"new data");
    assert!(card::metadata(&fs, ASIDES_FILE).unwrap().is_none());
    assert!(matches!(next.finished().as_slice(), [Finished::Job(done)] if done.end == JobEnd::Done));
}

#[test]
fn an_aside_whose_target_is_missing_is_put_back_at_start() {
    let (root, fs, state) = card("missing-target");
    write_file(&fs, "/dest/.save.sav.kgb-old", b"old save");
    write_file(&fs, "/dest/.game.kgb-old/data.bin", b"old folder");
    write_file(&fs, ASIDES_FILE, b"/dest/save.sav\n/dest/game\n");

    sweep(&fs, &state);

    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"old save");
    assert_eq!(std::fs::read(root.join("dest/game/data.bin")).unwrap(), b"old folder");
    assert!(!root.join("dest/.save.sav.kgb-old").exists() && !root.join("dest/.game.kgb-old").exists());
    assert!(logged(&state, "UNDO save.sav") && logged(&state, "UNDO game"));
    assert!(card::metadata(&fs, ASIDES_FILE).unwrap().is_none());
    assert!(state.finished().is_empty());
}

#[test]
fn an_aside_that_will_not_go_back_is_tried_again_at_the_next_start() {
    let (root, inner, state) = card("stuck-back");
    write_file(&inner, "/dest/.save.sav.kgb-old", b"old");
    write_file(&inner, ASIDES_FILE, b"/dest/save.sav\n");
    let stuck: Moment = Box::new(|op| matches!(op, Op::Rename(_, "/dest/save.sav")).then_some(Act::Fail));
    let snag = Snag { inner, state: state.clone(), at: stuck };

    sweep(&snag, &state);
    assert!(logged(&state, "REPLACE /dest/save.sav, old kept as /dest/.save.sav.kgb-old: "));
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/dest/save.sav\n");

    sweep(&snag.inner, &state);
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"old");
    assert!(card::metadata(&snag.inner, ASIDES_FILE).unwrap().is_none());
}

#[test]
fn bounded_digest_asides_follow_the_same_landed_and_missing_rules() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/asides-unit/bounded");
    let _ = std::fs::remove_dir_all(&root);
    let fs = HostFs::new(&root).unwrap().with_card_names().without_path_limit();
    card::ensure_dirs(&fs, dirs::APP).unwrap();
    let state = State::new(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });

    for letter in ['x', '\u{6f22}'] {
        let landed_name = format!("{}.sav", String::from(letter).repeat(251));
        let missing_name = format!("{}m.sav", String::from(letter).repeat(250));
        let landed = paths::join("/dest", &landed_name);
        let missing = paths::join("/dest", &missing_name);
        let landed_aside = Wrap::Aside.around(&landed);
        let missing_aside = Wrap::Aside.around(&missing);
        assert!(paths::name(&landed_aside).starts_with(".~") && paths::name(&landed_aside).ends_with(".kgb-old"));
        assert!(paths::name(&missing_aside).starts_with(".~") && paths::name(&missing_aside).ends_with(".kgb-old"));

        write_file(&fs, &landed, b"new");
        write_file(&fs, &landed_aside, b"old landed");
        write_file(&fs, &missing_aside, b"old missing");
        write_file(&fs, ASIDES_FILE, format!("{landed}\n{missing}\n").as_bytes());

        sweep(&fs, &state);

        assert_eq!(read_capped(&fs, &landed, 32).unwrap(), b"new");
        assert!(card::metadata(&fs, &landed_aside).unwrap().is_none(), "landed bounded aside removed");
        assert_eq!(read_capped(&fs, &missing, 32).unwrap(), b"old missing", "missing target put back");
        assert!(card::metadata(&fs, &missing_aside).unwrap().is_none());
    }
}

#[test]
fn sweep_refuses_nand_kept_undo_title_data_and_active_paths() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/asides-unit/guards");
    let _ = std::fs::remove_dir_all(&root);
    let sd = Arc::new(HostFs::new(root.join("sd")).unwrap());
    let ctr = Arc::new(HostFs::new(root.join("ctr")).unwrap().on(Storage::CtrNand));
    let twl = Arc::new(HostFs::new(root.join("twl")).unwrap().on(Storage::TwlNand));
    let storages = Storages::new(sd.clone()).with_nand(Some(ctr.clone()), Some(twl.clone())).with_nand_writes();
    card::ensure_dirs(sd.as_ref(), dirs::APP).unwrap();
    let state = State::new(Settings::default());

    let nand_ctr = "/:ctrnand/rw/sys/SecureInfo_A";
    let nand_twl = "/:twlnand/sys/HWINFO_S.dat";
    let undo_file = "/3ds/kgb/undo/1/0";
    let title_data = "/Nintendo 3DS/abc/save.sav";
    let active_file = "/dest/busy.sav";
    std::fs::create_dir_all(root.join("ctr/rw/sys")).unwrap();
    std::fs::write(root.join("ctr/rw/sys/SecureInfo_A"), b"new").unwrap();
    std::fs::write(root.join("ctr/rw/sys/.SecureInfo_A.kgb-old"), b"old").unwrap();
    std::fs::create_dir_all(root.join("twl/sys")).unwrap();
    std::fs::write(root.join("twl/sys/HWINFO_S.dat"), b"new").unwrap();
    std::fs::write(root.join("twl/sys/.HWINFO_S.dat.kgb-old"), b"old").unwrap();
    // Tracking a NAND path writes nothing to the SD journal.
    for path in [nand_ctr, nand_twl] {
        let guard = begin(sd.as_ref(), &state, path);
        assert!(card::metadata(sd.as_ref(), ASIDES_FILE).unwrap().is_none());
        guard.finish(false);
    }
    let sd_guarded = [SETTINGS_FILE, PLAYS_FILE, undo_file, title_data, active_file];
    for path in sd_guarded {
        write_file(sd.as_ref(), path, b"new");
        write_file(sd.as_ref(), &Wrap::Aside.around(path), b"old");
    }
    let guarded = [nand_ctr, nand_twl, SETTINGS_FILE, PLAYS_FILE, undo_file, title_data, active_file];
    let active = state.begin(StateJob::new(Kind::Upload, Subject::Path(active_file.into())), 1, Reach::Anywhere);
    write_file(sd.as_ref(), ASIDES_FILE, format!("{}\n", guarded.join("\n")).as_bytes());

    sweep(&storages, &state);

    for path in guarded {
        let aside = Wrap::Aside.around(path);
        assert!(card::metadata(&storages, &aside).unwrap().is_some(), "guarded aside kept: {aside}");
    }
    // Once idle, only the plain SD aside goes.
    drop(active);
    sweep(&storages, &state);
    assert!(card::metadata(&storages, &Wrap::Aside.around(active_file)).unwrap().is_none());
    for path in [nand_ctr, nand_twl, SETTINGS_FILE, PLAYS_FILE, undo_file, title_data] {
        let aside = Wrap::Aside.around(path);
        assert!(card::metadata(&storages, &aside).unwrap().is_some(), "still guarded: {aside}");
    }
}

#[test]
fn journal_recovery_reads_part_or_aside_and_discards_unterminated_lines() {
    for fallback in [Wrap::Part, Wrap::OldPart, Wrap::Aside].map(|wrap| wrap.around(ASIDES_FILE)) {
        let (root, fs, state) = card("journal-recover");
        write_file(&fs, "/dest/save.sav", b"new");
        write_file(&fs, "/dest/.save.sav.kgb-old", b"old");
        write_file(&fs, &fallback, b"/dest/save.sav\n");

        sweep(&fs, &state);

        assert!(!root.join("dest/.save.sav.kgb-old").exists(), "{fallback}");
        assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"new");
        assert!(card::metadata(&fs, &fallback).unwrap().is_none(), "{fallback}");
    }

    // Truncated part without newline falls through to aside fallback.
    let (root, fs, state) = card("journal-truncated-part");
    write_file(&fs, "/dest/good.sav", b"new good");
    write_file(&fs, "/dest/.good.sav.kgb-old", b"old good");
    write_file(&fs, "/dest/trunc.sav", b"new trunc");
    write_file(&fs, "/dest/.trunc.sav.kgb-old", b"old trunc");
    write_file(&fs, &card::part_path(ASIDES_FILE), b"/dest/trunc.sav");
    write_file(&fs, &Wrap::Aside.around(ASIDES_FILE), b"/dest/good.sav\n");

    sweep(&fs, &state);

    assert!(!root.join("dest/.good.sav.kgb-old").exists());
    assert!(root.join("dest/.trunc.sav.kgb-old").exists());
    assert!(card::metadata(&fs, &card::part_path(ASIDES_FILE)).unwrap().is_none());
    assert!(card::metadata(&fs, &Wrap::Aside.around(ASIDES_FILE)).unwrap().is_none());

    // Trailing unterminated fragment in the main journal is ignored.
    let (root, fs, state) = card("journal-trailing-fragment");
    write_file(&fs, "/dest/good.sav", b"new good");
    write_file(&fs, "/dest/.good.sav.kgb-old", b"old good");
    write_file(&fs, "/dest/trunc.sav", b"new trunc");
    write_file(&fs, "/dest/.trunc.sav.kgb-old", b"old trunc");
    write_file(&fs, ASIDES_FILE, b"/dest/good.sav\n/dest/trunc.sav");

    sweep(&fs, &state);

    assert!(!root.join("dest/.good.sav.kgb-old").exists());
    assert!(root.join("dest/.trunc.sav.kgb-old").exists());
}

#[test]
fn oversize_or_unreadable_journal_is_never_wiped_and_save_enforces_cap() {
    let (root, fs, state) = card("journal-oversize");
    let oversize = vec![b'a'; FILE_BYTES_MAX as usize + 1];
    write_file(&fs, ASIDES_FILE, &oversize);
    write_file(&fs, "/src/save.sav", b"new");
    write_file(&fs, "/dest/save.sav", b"old");

    sweep(&fs, &state);
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap().len(), oversize.len());

    let sources = vec!["/src/save.sav".to_string()];
    let active = begin_files(&state, Job::Copy, &sources, Reach::Anywhere);
    run_as(active, &fs, &state, Job::Copy, &sources, "/dest", OnClash::Replace);
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap().len(), oversize.len());

    // Save rejects entries exceeding the cap without writing.
    let (_, cap_fs, _) = card("journal-save-cap");
    let huge: Vec<String> = (0..4000).map(|i| format!("/dest/entry-{i:04}.sav")).collect();
    let error = save(&cap_fs, &huge).unwrap_err();
    assert_eq!(Failure::of_io(&error), Failure::TooLarge);
    assert!(card::metadata(&cap_fs, ASIDES_FILE).unwrap().is_none());

    // Unreadable journal is not overwritten by sweep or replace.
    let (root, inner, state) = card("journal-unreadable");
    write_file(&inner, ASIDES_FILE, b"/dest/kept.sav\n");
    write_file(&inner, "/src/save.sav", b"new");
    write_file(&inner, "/dest/save.sav", b"old");
    let deny_open: Moment = Box::new(|op| (op == Op::Open(ASIDES_FILE)).then_some(Act::Fail));
    let snag = Snag { inner, state: state.clone(), at: deny_open };

    sweep(&snag, &state);
    let sources = vec!["/src/save.sav".to_string()];
    let active = begin_files(&state, Job::Copy, &sources, Reach::Anywhere);
    run_as(active, &snag, &state, Job::Copy, &sources, "/dest", OnClash::Replace);
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/dest/kept.sav\n");
}

#[test]
fn clear_files_removes_fallbacks_before_the_journal_itself() {
    struct OrderFs {
        inner: HostFs,
        removed: Mutex<Vec<String>>,
    }
    impl Fs for OrderFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.inner.stat(path)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            self.inner.list(path, each)
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            self.inner.open(path)
        }
        fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            self.inner.create(path, size)
        }
        fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            self.inner.append(path, size)
        }
        fn mkdir(&self, path: &str) -> io::Result<()> {
            self.inner.mkdir(path)
        }
        fn remove_file(&self, path: &str) -> io::Result<()> {
            self.removed.locked().push(path.to_string());
            self.inner.remove_file(path)
        }
        fn remove_dir(&self, path: &str) -> io::Result<()> {
            self.inner.remove_dir(path)
        }
        fn rename(&self, from: &str, to: &str) -> io::Result<()> {
            self.inner.rename(from, to)
        }
        fn space(&self) -> io::Result<Space> {
            self.inner.space()
        }
    }

    let (_, inner, _) = card("clear-order");
    let part = card::part_path(ASIDES_FILE);
    let aside = card::aside_path(ASIDES_FILE);
    write_file(&inner, ASIDES_FILE, b"/dest/save.sav\n");
    write_file(&inner, &part, b"/dest/save.sav\n");
    write_file(&inner, &aside, b"/dest/save.sav\n");
    let fs = OrderFs { inner, removed: Mutex::default() };

    clear_files(&fs).unwrap();

    assert_eq!(fs.removed.locked().as_slice(), [part, aside, ASIDES_FILE.to_string()]);
}
