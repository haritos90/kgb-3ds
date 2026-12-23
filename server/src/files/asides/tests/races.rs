//! Concurrency, crash and cancellation tests for replace set-asides.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use super::*;
use crate::card;
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::files::{Job, begin as begin_files, run_as};
use crate::host::HostFs;
use crate::lock::{CondvarExt, LockExt};
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::{Finished, Job as StateJob, JobEnd, Kind, Reach, Subject};
use crate::storage::{ASIDES_FILE, OnClash};

/// Card wrapper running a hook around targeted card ops.
struct HookFs<F> {
    inner: HostFs,
    on_stat: F,
}

impl<F: Fn(&HostFs, &str) + Send + Sync> Fs for HookFs<F> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        let entry = self.inner.stat(path)?;
        (self.on_stat)(&self.inner, path);
        Ok(entry)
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

#[test]
fn concurrent_replace_waits_for_sweep_and_keeps_its_own_journal_entry() {
    struct Gate {
        /// `(entered, release)` behind one lock for the condvar.
        state: Mutex<(bool, bool)>,
        wake: Condvar,
    }
    struct GatedRemove {
        inner: HostFs,
        gate: Arc<Gate>,
    }
    impl Fs for GatedRemove {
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
            if path == "/dest/.save.sav.kgb-old" {
                let mut state = self.gate.state.locked();
                state.0 = true;
                self.gate.wake.notify_all();
                while !state.1 {
                    state = self.gate.wake.wait_locked(state);
                }
            }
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

    let (root, fs, state) = card("concurrent-sweep-replace");
    write_file(&fs, "/src/save.sav", b"v3");
    write_file(&fs, "/dest/save.sav", b"v2");
    write_file(&fs, "/dest/.save.sav.kgb-old", b"v1");
    write_file(&fs, ASIDES_FILE, b"/dest/save.sav\n");

    let gate = Arc::new(Gate { state: Mutex::new((false, false)), wake: Condvar::new() });
    let sweep_fs = GatedRemove { inner: HostFs::new(&root).unwrap(), gate: gate.clone() };
    let sweep_state = state.clone();
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    let sweeper = thread::spawn(move || sweep(&sweep_fs, &sweep_state));

    // Wait until sweep holds the sweeping fence inside remove.
    let mut flags = gate.state.locked();
    while !flags.0 {
        flags = gate.wake.wait_locked(flags);
    }
    drop(flags);

    // A concurrent replace must wait until sweep finishes retiring.
    let replaced_before_release = Arc::new(AtomicBool::new(false));
    let rename_flag = replaced_before_release.clone();
    let gate_check = gate.clone();
    let fail_drop: Moment = Box::new(move |op| match op {
        Op::Rename("/dest/save.sav", "/dest/.save.sav.kgb-old") => {
            if !gate_check.state.locked().1 {
                rename_flag.store(true, Ordering::SeqCst);
            }
            None
        }
        Op::Remove("/dest/.save.sav.kgb-old") => Some(Act::Fail),
        _ => None,
    });
    let replace_fs = Snag { inner: HostFs::new(&root).unwrap(), state: state.clone(), at: fail_drop };
    let replace_state = state.clone();
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    let replacer = thread::spawn(move || {
        let sources = vec!["/src/save.sav".to_string()];
        let active = begin_files(&replace_state, Job::Copy, &sources, Reach::Anywhere);
        run_as(active, &replace_fs, &replace_state, Job::Copy, &sources, "/dest", OnClash::Replace);
    });

    thread::sleep(Duration::from_millis(30));
    assert!(!replaced_before_release.load(Ordering::SeqCst));

    gate.state.locked().1 = true;
    gate.wake.notify_all();
    sweeper.join().unwrap();
    replacer.join().unwrap();

    assert!(!replaced_before_release.load(Ordering::SeqCst));
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"v3");
    assert_eq!(std::fs::read(root.join("dest/.save.sav.kgb-old")).unwrap(), b"v2");
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/dest/save.sav\n");
}

#[test]
fn target_vanishing_between_scan_and_drop_goes_back_at_the_next_start() {
    let (root, inner, state) = card("vanished-before-drop");
    write_file(&inner, "/dest/save.sav", b"new");
    write_file(&inner, "/dest/.save.sav.kgb-old", b"old");
    write_file(&inner, ASIDES_FILE, b"/dest/save.sav\n");

    let seen = AtomicUsize::new(0);
    let fs = HookFs {
        inner,
        on_stat: move |card: &HostFs, path: &str| {
            if path == "/dest/save.sav" && seen.fetch_add(1, Ordering::SeqCst) == 0 {
                let _ = card.remove_file(path);
            }
        },
    };

    sweep(&fs, &state);

    assert_eq!(std::fs::read(root.join("dest/.save.sav.kgb-old")).unwrap(), b"old");
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/dest/save.sav\n");
    assert!(state.finished().is_empty());

    sweep(&fs, &state);
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"old");
    assert!(card::metadata(&fs.inner, ASIDES_FILE).unwrap().is_none());
}

#[test]
fn root_folder_job_blocks_root_aside_without_rewriting_journal() {
    let (root, inner, state) = card("root-folder-overlap");
    write_file(&inner, "/save.sav", b"new");
    write_file(&inner, "/.save.sav.kgb-old", b"old");
    write_file(&inner, ASIDES_FILE, b"/save.sav\n");

    let creates = Arc::new(AtomicUsize::new(0));
    let count = creates.clone();
    let part = card::part_path(ASIDES_FILE);
    let watch: Moment = Box::new(move |op| {
        if matches!(op, Op::Create(path) if path == part) {
            count.fetch_add(1, Ordering::SeqCst);
        }
        None
    });
    let fs = Snag { inner, state: state.clone(), at: watch };
    let root_job = state.begin(
        StateJob::new(Kind::Delete, Subject::InFolder { folder: "/".into(), count: 1 }),
        1,
        Reach::Anywhere,
    );

    sweep(&fs, &state);

    assert!(root.join(".save.sav.kgb-old").exists());
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/save.sav\n");
    assert_eq!(creates.load(Ordering::SeqCst), 0);
    assert!(state.finished().is_empty());

    drop(root_job);
    sweep(&fs, &state);
    assert!(!root.join(".save.sav.kgb-old").exists());
    assert!(card::metadata(&fs, ASIDES_FILE).unwrap().is_none());
}

#[test]
fn an_old_that_could_not_go_back_is_never_deleted_at_start() {
    let (root, inner, state) = card("stranded");
    write_file(&inner, "/src/save.sav", b"new");
    write_file(&inner, "/dest/save.sav", b"old");
    let fail_land_and_putback: Moment = Box::new(|op| {
        matches!(op, Op::Rename("/dest/.save.sav.kgb-copy" | "/dest/.save.sav.kgb-old", "/dest/save.sav"))
            .then_some(Act::Fail)
    });
    let fs = Snag { inner, state: state.clone(), at: fail_land_and_putback };

    let sources = vec!["/src/save.sav".to_string()];
    let active = begin_files(&state, Job::Copy, &sources, Reach::Anywhere);
    run_as(active, &fs, &state, Job::Copy, &sources, "/dest", OnClash::Replace);

    assert_eq!(std::fs::read(root.join("dest/.save.sav.kgb-old")).unwrap(), b"old");
    assert!(!root.join("dest/save.sav").exists());
    let journal = std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap();
    assert_eq!(journal, b"back /dest/save.sav\n");

    // Its name taken since, it lands beside.
    write_file(&fs.inner, "/dest/save.sav", b"blank");
    sweep(&fs.inner, &state);
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"blank");
    assert_eq!(std::fs::read(root.join("dest/save (2).sav")).unwrap(), b"old");
    assert!(!root.join("dest/.save.sav.kgb-old").exists() && !root.join("3ds/kgb/asides-v1").exists());

    // Its name still free, it goes back there.
    std::fs::rename(root.join("dest/save (2).sav"), root.join("dest/.save.sav.kgb-old")).unwrap();
    std::fs::remove_file(root.join("dest/save.sav")).unwrap();
    write_file(&fs.inner, ASIDES_FILE, &journal);
    sweep(&fs.inner, &state);
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"old");
}

#[test]
fn failed_preexisting_drop_and_rename_preserves_journal_entry() {
    let (root, inner, state) = card("preexisting-drop-fail");
    write_file(&inner, "/src/save.sav", b"v3");
    write_file(&inner, "/dest/save.sav", b"v2");
    write_file(&inner, "/dest/.save.sav.kgb-old", b"v1");
    write_file(&inner, ASIDES_FILE, b"/dest/save.sav\n");

    let fail_preexisting: Moment = Box::new(|op| {
        matches!(op, Op::Remove("/dest/.save.sav.kgb-old") | Op::Rename("/dest/save.sav", "/dest/.save.sav.kgb-old"))
            .then_some(Act::Fail)
    });
    let fs = Snag { inner, state: state.clone(), at: fail_preexisting };

    let sources = vec!["/src/save.sav".to_string()];
    let active = begin_files(&state, Job::Copy, &sources, Reach::Anywhere);
    run_as(active, &fs, &state, Job::Copy, &sources, "/dest", OnClash::Replace);

    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/dest/save.sav\n");
    assert_eq!(std::fs::read(root.join("dest/.save.sav.kgb-old")).unwrap(), b"v1");
    assert_eq!(std::fs::read(root.join("dest/save.sav")).unwrap(), b"v2");
}

#[test]
fn cancelling_a_folder_sweep_stops_between_files_and_keeps_journal_entry() {
    let (root, inner, state) = card("cancel-folder-sweep");
    write_file(&inner, "/dest/game/new.bin", b"new");
    write_file(&inner, "/dest/.game.kgb-old/a.bin", b"old a");
    write_file(&inner, "/dest/.game.kgb-old/b.bin", b"old b");
    write_file(&inner, ASIDES_FILE, b"/dest/game\n");

    let cancelled = AtomicBool::new(false);
    let cancel_first: Moment = Box::new(move |op| {
        if matches!(op, Op::Remove(path) if path.starts_with("/dest/.game.kgb-old/"))
            && !cancelled.swap(true, Ordering::SeqCst)
        {
            Some(Act::Cancel)
        } else {
            None
        }
    });
    let fs = Snag { inner, state: state.clone(), at: cancel_first };

    sweep(&fs, &state);

    assert!(root.join("dest/.game.kgb-old").exists());
    let left = root.join("dest/.game.kgb-old/a.bin").exists() || root.join("dest/.game.kgb-old/b.bin").exists();
    assert!(left, "remaining child file stayed after cancel");
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/dest/game\n");
    assert!(matches!(state.finished().as_slice(), [Finished::Job(done)] if done.end == JobEnd::Cancelled));

    // Next start finishes deleting the remaining folder and retires it.
    let next = State::new(Settings::default());
    sweep(&fs.inner, &next);
    assert!(!root.join("dest/.game.kgb-old").exists());
    assert!(card::metadata(&fs.inner, ASIDES_FILE).unwrap().is_none());
}

#[test]
fn claiming_candidate_before_drop_skips_without_empty_job_row() {
    let (root, fs, state) = card("claimed-before-drop");
    write_file(&fs, "/dest/save.sav", b"new");
    write_file(&fs, "/dest/.save.sav.kgb-old", b"old");
    write_file(&fs, ASIDES_FILE, b"/dest/save.sav\n");

    let claim = state.claim("/dest/save.sav", None, false).unwrap();
    drop_landed(&fs, &state, &[("/dest/save.sav".into(), "/dest/.save.sav.kgb-old".into())]);
    drop(claim);

    assert!(root.join("dest/.save.sav.kgb-old").exists());
    assert_eq!(std::fs::read(root.join("3ds/kgb/asides-v1")).unwrap(), b"/dest/save.sav\n");
    assert!(state.finished().is_empty());
}
