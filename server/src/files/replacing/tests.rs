use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::card::dirs;
use crate::config::{Settings, UndoSpace};
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::files::{Job, begin, run_as};
use crate::host::HostFs;
use crate::state::{Finished, Reach, State};
use crate::storage::OnClash;
use crate::undo;

mod cuts;
mod long;

/// `/save.sav` and `/game` new; `/dest` holds older ones of both.
fn card(name: &str, undo_space: UndoSpace, at: Moment) -> (PathBuf, Snag, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/replacing-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("game")).unwrap();
    std::fs::create_dir_all(root.join("dest/game")).unwrap();
    std::fs::write(root.join("save.sav"), b"new").unwrap();
    std::fs::write(root.join("game/data.bin"), b"new data").unwrap();
    std::fs::write(root.join("dest/save.sav"), b"old").unwrap();
    std::fs::write(root.join("dest/game/old.bin"), b"old data").unwrap();
    std::fs::write(root.join("dest/game/more.bin"), b"more old").unwrap();
    let state = State::new(Settings { undo_space, ..Settings::default() });
    let fs = Snag { inner: HostFs::new(&root).unwrap(), state: state.clone(), at };
    (root, fs, state)
}

/// Runs `job` as Files does; its last log line.
fn paste(fs: &Snag, state: &Arc<State>, job: Job, source: &str) -> String {
    let sources = vec![source.to_string()];
    run_as(begin(state, job, &sources, Reach::Anywhere), fs, state, job, &sources, "/dest", OnClash::Replace);
    state.with_log_since(0, |mut fresh| {
        fresh.lines.next_back().map_or_default(|line| line.text(lang::Language::DEFAULT.locale()))
    })
}

fn logged(state: &State, start: &str) -> bool {
    state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|line| line.text(lang::Language::DEFAULT.locale()).starts_with(start))
    })
}

/// Every name under `/dest` with what each file holds.
fn left(root: &Path) -> Vec<String> {
    fn walk(folder: &Path, prefix: &str, names: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().unwrap().is_dir() {
                names.push(format!("{name}/"));
                walk(&entry.path(), &format!("{name}/"), names);
            } else {
                names.push(format!("{name}={}", String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap())));
            }
        }
    }
    let mut names = Vec::new();
    walk(&root.join("dest"), "", &mut names);
    names.sort();
    names
}

/// Acts at each stat of `at` once a spare exists.
fn after_spare(act: Act, at: &'static str) -> Moment {
    let made = AtomicBool::new(false);
    Box::new(move |op| match op {
        Op::Create(path) if path.contains(".kgb-copy") => {
            made.store(true, Ordering::Relaxed);
            None
        }
        Op::Stat(path) if path == at && made.load(Ordering::Relaxed) => Some(act),
        _ => None,
    })
}

/// Acts at each operation `pick` matches.
fn on(act: Act, pick: impl Fn(Op) -> bool + Send + Sync + 'static) -> Moment {
    Box::new(move |op| pick(op).then_some(act))
}

const OLD_FILE: [&str; 4] = ["game/", "game/more.bin=more old", "game/old.bin=old data", "save.sav=old"];
const NEW_FILE: [&str; 4] = ["game/", "game/more.bin=more old", "game/old.bin=old data", "save.sav=new"];
const NEW_FOLDER: [&str; 3] = ["game/", "game/data.bin=new data", "save.sav=old"];

#[test]
fn a_cancel_after_the_copy_and_before_the_set_aside_keeps_the_old() {
    for (source, at) in [("/save.sav", "/dest/save.sav"), ("/game", "/dest/game")] {
        let (root, fs, state) = card("before-aside", UndoSpace::OFF, after_spare(Act::Cancel, at));
        let line = paste(&fs, &state, Job::Copy, source);
        assert!(line.ends_with(": cancelled, 0 files kept"), "{line}");
        assert_eq!(left(&root), OLD_FILE, "{source}");
    }
}

#[test]
fn a_set_aside_that_fails_keeps_the_old() {
    let (root, fs, state) = card(
        "aside-fails",
        UndoSpace::OFF,
        on(Act::Fail, |op| op == Op::Rename("/dest/save.sav", "/dest/.save.sav.kgb-old")),
    );
    assert!(paste(&fs, &state, Job::Copy, "/save.sav").ends_with(": 1 not copied"));
    assert_eq!(left(&root), OLD_FILE);
}

#[test]
fn a_landing_that_fails_puts_the_old_back() {
    let landing = on(Act::Fail, |op| matches!(op, Op::Rename(from, "/dest/save.sav") if from.contains(".kgb-copy")));
    let (root, fs, state) = card("landing-fails", UndoSpace::OFF, landing);
    assert!(paste(&fs, &state, Job::Copy, "/save.sav").ends_with(": 1 not copied"));
    assert_eq!(left(&root), OLD_FILE);
    assert!(!logged(&state, "REPLACE"));
}

#[test]
fn a_landing_and_a_put_back_that_fail_keep_the_old_aside_and_say_where() {
    let (root, fs, state) =
        card("stranded", UndoSpace::OFF, on(Act::Fail, |op| matches!(op, Op::Rename(_, "/dest/save.sav"))));
    assert!(paste(&fs, &state, Job::Copy, "/save.sav").ends_with(": 1 not copied"));
    assert_eq!(left(&root), [".save.sav.kgb-old=old", "game/", "game/more.bin=more old", "game/old.bin=old data"]);
    assert!(logged(&state, "REPLACE /dest/save.sav, old kept as /dest/.save.sav.kgb-old: "));
}

#[test]
fn a_cancel_at_the_set_aside_still_lands_and_drops_the_whole_old() {
    let (root, fs, state) =
        card("at-aside", UndoSpace::OFF, on(Act::Cancel, |op| op == Op::Rename("/dest/game", "/dest/.game.kgb-old")));
    assert_eq!(paste(&fs, &state, Job::Copy, "/game"), "COPY game 8B: cancelled, 1 files kept");
    assert_eq!(left(&root), NEW_FOLDER);
}

#[test]
fn a_cancel_while_the_old_is_dropped_drops_it_whole() {
    let (root, fs, state) = card(
        "mid-drop",
        UndoSpace::OFF,
        on(Act::Cancel, |op| matches!(op, Op::Remove(path) if path.starts_with("/dest/.game.kgb-old/"))),
    );
    assert_eq!(paste(&fs, &state, Job::Copy, "/game"), "COPY game 8B: cancelled, 1 files kept");
    assert_eq!(left(&root), NEW_FOLDER);
}

#[test]
fn a_cancelled_job_dropping_its_old_still_counts_as_writing() {
    let unseen = Arc::new(AtomicBool::new(false));
    let (found, watched) = (unseen.clone(), Arc::new(std::sync::OnceLock::<Arc<State>>::new()));
    let looked = watched.clone();
    let at = on(Act::Cancel, move |op| {
        let is_dropping = matches!(op, Op::Remove(path) if path.starts_with("/dest/.game.kgb-old/"));
        // Leaving and closing wait while this holds.
        if is_dropping && !looked.get().is_some_and(|state| state.is_writing()) {
            found.store(true, Ordering::Relaxed);
        }
        is_dropping
    });
    let (root, fs, state) = card("drop-writing", UndoSpace::OFF, at);
    watched.set(state.clone()).ok();
    assert_eq!(paste(&fs, &state, Job::Copy, "/game"), "COPY game 8B: cancelled, 1 files kept");
    assert_eq!(left(&root), NEW_FOLDER);
    assert!(!unseen.load(Ordering::Relaxed));
}

#[test]
fn a_drop_that_fails_is_logged_and_the_new_stays() {
    let (root, fs, state) =
        card("drop-fails", UndoSpace::OFF, on(Act::Fail, |op| op == Op::Remove("/dest/.save.sav.kgb-old")));
    assert_eq!(paste(&fs, &state, Job::Copy, "/save.sav"), "COPY save.sav 3B: 1 replaced");
    assert_eq!(
        left(&root),
        [".save.sav.kgb-old=old", "game/", "game/more.bin=more old", "game/old.bin=old data", "save.sav=new"]
    );
    assert!(logged(&state, "REMOVE /dest/.save.sav.kgb-old: "));
}

#[test]
fn a_leftover_old_goes_before_the_next_replace_or_stops_it() {
    let (root, fs, state) =
        card("leftover", UndoSpace::OFF, on(Act::Cancel, |op| op == Op::Remove("/dest/.game.kgb-old/stale.bin")));
    std::fs::create_dir_all(root.join("dest/.game.kgb-old")).unwrap();
    std::fs::write(root.join("dest/.game.kgb-old/stale.bin"), b"stale").unwrap();
    std::fs::write(root.join("dest/.game.kgb-old/stale2.bin"), b"stale").unwrap();
    assert_eq!(paste(&fs, &state, Job::Copy, "/game"), "COPY game 8B: cancelled, 1 files kept");
    assert_eq!(left(&root), NEW_FOLDER);

    let (root, fs, state) =
        card("leftover-stuck", UndoSpace::OFF, on(Act::Fail, |op| op == Op::Remove("/dest/.save.sav.kgb-old")));
    std::fs::write(root.join("dest/.save.sav.kgb-old"), b"stale").unwrap();
    assert!(paste(&fs, &state, Job::Copy, "/save.sav").ends_with(": 1 not copied"));
    assert_eq!(
        left(&root),
        [".save.sav.kgb-old=stale", "game/", "game/more.bin=more old", "game/old.bin=old data", "save.sav=old"]
    );
    assert!(logged(&state, "REMOVE /dest/.save.sav.kgb-old: "));
}

#[test]
fn a_source_that_vanishes_keeps_the_old() {
    let (root, fs, state) = card("emptied", UndoSpace::OFF, on(Act::Empty, |op| op == Op::Open("/save.sav")));
    assert!(paste(&fs, &state, Job::Copy, "/save.sav").ends_with(": 1 not copied"));
    assert_eq!(left(&root), OLD_FILE);

    let (root, fs, state) =
        card("gone", UndoSpace::OFF, on(Act::Gone, |op| op == Op::Rename("/save.sav", "/dest/save.sav")));
    assert!(paste(&fs, &state, Job::Move, "/save.sav").ends_with(": 1 not moved"));
    assert_eq!(left(&root), OLD_FILE);
}

#[test]
fn a_move_that_replaces_drops_the_whole_old_though_cancelled() {
    let (root, fs, state) =
        card("move", UndoSpace::OFF, on(Act::Cancel, |op| op == Op::Rename("/dest/game", "/dest/.game.kgb-old")));
    assert_eq!(paste(&fs, &state, Job::Move, "/game"), "MOVE game: cancelled, 1 of 1 moved, rest kept");
    assert_eq!(left(&root), NEW_FOLDER);
    assert!(!root.join("game").exists());
}

/// The undo entry of the job that ended last.
fn undo_of_last(state: &State) -> Option<u32> {
    match state.finished().pop() {
        Some(Finished::Job(done)) => done.undo,
        _ => None,
    }
}

/// The entry folders in the undo space.
fn entry_folders(root: &Path) -> usize {
    let space = root.join(&dirs::UNDO[1..]);
    std::fs::read_dir(space).map_or(0, |list| list.filter(|entry| entry.as_ref().unwrap().path().is_dir()).count())
}

#[test]
fn a_landing_that_fails_takes_the_old_back_from_undo_and_leaves_no_entry() {
    let (root, fs, state) = card(
        "undo-back",
        Settings::default().undo_space,
        on(Act::Fail, |op| matches!(op, Op::Rename(from, "/dest/save.sav") if from.contains(".kgb-copy"))),
    );
    assert!(paste(&fs, &state, Job::Copy, "/save.sav").ends_with(": 1 not copied"));
    assert_eq!(left(&root), OLD_FILE);
    assert!(undo::entries(&fs, &state).unwrap().is_empty() && undo_of_last(&state).is_none());
    assert_eq!(entry_folders(&root), 0);
}

#[test]
fn an_old_that_cannot_leave_undo_stays_listed_and_said() {
    let (root, fs, state) = card(
        "undo-stuck",
        Settings::default().undo_space,
        on(Act::Fail, |op| matches!(op, Op::Rename(_, "/dest/save.sav"))),
    );
    assert!(paste(&fs, &state, Job::Copy, "/save.sav").ends_with(": 1 not copied"));
    assert_eq!(left(&root), ["game/", "game/more.bin=more old", "game/old.bin=old data"]);
    let kept = undo::entries(&fs, &state).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(undo_of_last(&state), Some(kept[0].id));
    let at = kept[0].stored(&kept[0].items[0]);
    assert!(logged(&state, &format!("REPLACE /dest/save.sav, old kept as {at}: ")));
    let fs = Snag { inner: fs.inner, state: state.clone(), at: Box::new(|_| None) };
    undo::restore(&fs, &state, kept[0].id).unwrap();
    assert_eq!(left(&root), OLD_FILE);
}

#[test]
fn an_old_larger_than_the_undo_space_goes_forever_and_the_log_says_so() {
    let small = UndoSpace::ALL[1];
    let (root, fs, state) = card("undo-small", small, Box::new(|_| None));
    std::fs::File::create(root.join("dest/save.sav")).unwrap().set_len(small.bytes() + 1).unwrap();
    assert_eq!(paste(&fs, &state, Job::Copy, "/save.sav"), "COPY save.sav 3B: 1 replaced");
    assert_eq!(left(&root), NEW_FILE);
    assert!(logged(&state, "KEEP save.sav for undo: the undo space is off or too small"));
}

#[test]
fn an_old_the_undo_space_fails_to_take_stays_and_so_does_the_new() {
    let (root, fs, state) = card(
        "undo-refuses",
        Settings::default().undo_space,
        on(Act::Fail, |op| matches!(op, Op::Rename("/dest/save.sav", to) if to.starts_with(dirs::UNDO))),
    );
    assert_eq!(paste(&fs, &state, Job::Copy, "/save.sav"), "COPY save.sav 3B: 1 not copied");
    assert_eq!(paste(&fs, &state, Job::Move, "/save.sav"), "MOVE save.sav: 1 not moved");
    assert_eq!(left(&root), OLD_FILE);
    assert!(root.join("save.sav").exists() && logged(&state, "KEEP save.sav for undo: "));
    assert_eq!(entry_folders(&root), 0);
}
