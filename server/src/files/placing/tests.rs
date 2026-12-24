use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::card::{create_empty, dirs, spare_path};
use crate::config::{Settings, UndoSpace};
use crate::failure::Failure;
use crate::files::tripwire::{Act, Moment, Op, Snag, Tripwire, power_lost_at};
use crate::files::{Job, begin, move_across, run_as};
use crate::host::HostFs;
use crate::platform::Fs;
use crate::state::{Finished, JobEnd, Reach, State};
use crate::storage::joined::Storages;
use crate::storage::{OnClash, Storage};
use crate::undo;

/// `/save.sav` and `/game` new; `/dest` holds older ones of both.
fn card(name: &str) -> (PathBuf, HostFs, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/placing-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("game")).unwrap();
    std::fs::create_dir_all(root.join("dest/game")).unwrap();
    std::fs::write(root.join("save.sav"), b"new").unwrap();
    std::fs::write(root.join("game/data.bin"), b"new data").unwrap();
    std::fs::write(root.join("dest/save.sav"), b"old").unwrap();
    std::fs::write(root.join("dest/game/old.bin"), b"old data").unwrap();
    (root.clone(), HostFs::new(&root).unwrap(), State::new(Settings::default()))
}

/// Runs `job` as Files does; its last log line.
fn paste(fs: &dyn Fs, state: &Arc<State>, job: Job, sources: &[&str], target: &str, on_clash: OnClash) -> String {
    let sources: Vec<String> = sources.iter().map(ToString::to_string).collect();
    run_as(begin(state, job, &sources, Reach::Anywhere), fs, state, job, &sources, target, on_clash);
    state.with_log_since(0, |mut fresh| {
        fresh.lines.next_back().map_or_default(|line| line.text(lang::Language::DEFAULT.locale()))
    })
}

fn has_logged(state: &State, text: &str) -> bool {
    state.with_log_since(0, |mut fresh| fresh.lines.any(|line| line.text(lang::Language::DEFAULT.locale()) == text))
}

fn read(root: &Path, path: &str) -> String {
    String::from_utf8(std::fs::read(root.join(path)).unwrap()).unwrap()
}

/// The undo entry of the job that ended last.
fn undo_of_last(state: &State) -> Option<u32> {
    match state.finished().pop() {
        Some(Finished::Job(done)) => done.undo,
        _ => None,
    }
}

#[test]
fn a_copy_onto_taken_names_fails_skips_or_keeps_both() {
    let (root, fs, state) = card("copy");
    let sources = ["/save.sav", "/game"];
    assert_eq!(paste(&fs, &state, Job::Copy, &sources, "/dest", OnClash::Fail), "COPY 2 items 11B: 2 not copied");
    assert!(has_logged(&state, "COPY save.sav: exists already"));
    assert_eq!(paste(&fs, &state, Job::Copy, &sources, "/dest", OnClash::Skip), "COPY 2 items 0B: 2 skipped");
    assert!(!root.join("dest/game/data.bin").exists());
    assert_eq!(paste(&fs, &state, Job::Copy, &sources, "/dest", OnClash::Rename), "COPY 2 items 11B: 2 renamed");
    assert_eq!(
        (read(&root, "dest/save (2).sav"), read(&root, "dest/game (2)/data.bin")),
        ("new".into(), "new data".into())
    );
    assert_eq!((read(&root, "dest/save.sav"), read(&root, "dest/game/old.bin")), ("old".into(), "old data".into()));
    paste(&fs, &state, Job::Copy, &["/save.sav"], "/dest", OnClash::Rename);
    assert_eq!(read(&root, "dest/save (3).sav"), "new", "the next free number");
}

#[test]
fn a_name_that_cannot_be_looked_up_is_not_free() {
    let (root, inner, state) = card("unread-name");
    let at: Moment = Box::new(|op| (op == Op::Stat("/dest/save.sav")).then_some(Act::Fail));
    let fs = Snag { inner, state: state.clone(), at };
    let line = paste(&fs, &state, Job::Copy, &["/save.sav"], "/dest", OnClash::Fail);
    assert_eq!((line.as_str(), read(&root, "dest/save.sav").as_str()), ("COPY save.sav 3B: 1 not copied", "old"));
    assert!(move_across(&fs, None, "/save.sav", "/dest/save.sav", None).is_err());
    assert!(create_empty(&fs, "/dest/save.sav").is_err());
    assert_eq!((read(&root, "save.sav"), read(&root, "dest/save.sav")), ("new".into(), "old".into()));
}

#[test]
fn a_card_whose_room_cannot_be_read_takes_no_copy() {
    let (root, inner, state) = card("unread-room");
    let fs = Snag { inner, state: state.clone(), at: Box::new(|op| (op == Op::Space).then_some(Act::Fail)) };
    paste(&fs, &state, Job::Copy, &["/save.sav"], "/game", OnClash::Fail);
    assert!(!root.join("game/save.sav").exists());
    let Some(Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    assert!(matches!(&done.end, JobEnd::Failed(fault) if fault.failure == Failure::AccessDenied), "{:?}", done.end);
    assert_eq!(paste(&fs, &state, Job::Move, &["/save.sav"], "/game", OnClash::Fail), "MOVE save.sav");
}

#[test]
fn a_replace_keeps_each_old_item_for_undo() {
    let (root, fs, state) = card("replace");
    let line = paste(&fs, &state, Job::Copy, &["/save.sav", "/game"], "/dest", OnClash::Replace);
    assert_eq!(line, "COPY 2 items 11B: 2 replaced");
    assert_eq!(read(&root, "dest/save.sav"), "new");
    assert!(root.join("dest/game/data.bin").exists() && !root.join("dest/game/old.bin").exists());
    assert!(fs.stat(&spare_path("/dest/save.sav")).is_err() && fs.stat(&spare_path("/dest/game")).is_err());
    let kept = undo::entries(&fs, &state).unwrap();
    assert_eq!(kept.len(), 2, "one entry for each replaced item");
    assert_eq!(undo_of_last(&state), Some(kept[1].id));
    undo::restore(&fs, &state, kept[0].id).unwrap();
    assert_eq!(read(&root, "dest/save.sav"), "old", "the old comes back on its name");
}

/// The names in `folder`, sorted.
fn names(root: &Path, folder: &str) -> Vec<String> {
    let list = std::fs::read_dir(root.join(folder)).unwrap();
    let mut names: Vec<String> = list.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn a_copy_cut_short_stands_under_no_final_name_and_the_next_one_lands() {
    for (source, cut_at, spare, whole) in [
        ("/save.sav", "save.sav", ".save.sav.kgb-copy", "into/save.sav"),
        ("/game", "data.bin", ".game.kgb-copy", "into/game/data.bin"),
    ] {
        let (root, inner, state) = card("cut-copy");
        std::fs::create_dir(root.join("into")).unwrap();
        let expected = std::fs::read(root.join(whole.trim_start_matches("into/"))).unwrap();
        let fs = Snag { inner, state: state.clone(), at: power_lost_at(cut_at) };
        paste(&fs, &state, Job::Copy, &[source], "/into", OnClash::Fail);
        assert_eq!(names(&root, "into"), [spare], "{source}");
        // Its room is free before the next copy is weighed.
        let leftover = root.join("into").join(spare);
        let at: Moment = Box::new(move |op| (op == Op::Space && leftover.exists()).then_some(Act::Fail));
        let fs = Snag { inner: fs.inner, state: state.clone(), at };
        let line = paste(&fs, &state, Job::Copy, &[source], "/into", OnClash::Fail);
        assert!(!line.contains("not copied"), "{line}");
        assert_eq!(names(&root, "into"), [source.trim_start_matches('/')]);
        assert_eq!(std::fs::read(root.join(whole)).unwrap(), expected);
    }
}

#[test]
fn a_stopped_folder_copy_keeps_its_whole_files_under_its_name() {
    let (root, inner, state) = card("stopped-folder");
    std::fs::write(root.join("game/more.bin"), b"more new").unwrap();
    std::fs::create_dir(root.join("into")).unwrap();
    let made = AtomicUsize::new(0);
    let is_second = move |op: Op| {
        matches!(op, Op::Create(path) if path.starts_with("/into")) && made.fetch_add(1, Ordering::Relaxed) == 1
    };
    let fs = Snag { inner, state: state.clone(), at: Box::new(move |op| is_second(op).then_some(Act::Cancel)) };
    let line = paste(&fs, &state, Job::Copy, &["/game"], "/into", OnClash::Fail);
    assert!(line.ends_with(": cancelled, 1 files kept"), "{line}");
    assert_eq!((names(&root, "into"), names(&root, "into/game").len()), (vec!["game".into()], 1));
}

#[test]
fn a_move_between_storages_cut_short_keeps_the_source_and_a_spare() {
    let (root, inner, state) = card("cut-move");
    std::fs::create_dir(root.join("into")).unwrap();
    let fs = Snag { inner, state, at: power_lost_at("data.bin") };
    move_across(&fs, None, "/game", "/into/game", None).unwrap_err();
    assert_eq!(
        (names(&root, "into"), read(&root, "game/data.bin")),
        (vec![".game.kgb-copy".into()], "new data".into())
    );
    move_across(&fs.inner, None, "/game", "/into/game", None).unwrap();
    assert_eq!((names(&root, "into"), read(&root, "into/game/data.bin")), (vec!["game".into()], "new data".into()));
    assert!(!root.join("game").exists());
}

#[test]
fn a_replace_clears_the_spare_a_cut_one_left() {
    let (root, fs, state) = card("stale-spare");
    std::fs::create_dir(root.join("dest/.game.kgb-copy")).unwrap();
    std::fs::write(root.join("dest/.game.kgb-copy/stale.bin"), b"stale").unwrap();
    assert_eq!(paste(&fs, &state, Job::Copy, &["/game"], "/dest", OnClash::Replace), "COPY game 8B: 1 replaced");
    assert_eq!(
        (names(&root, "dest"), names(&root, "dest/game")),
        (vec!["game".into(), "save.sav".into()], vec!["data.bin".into()])
    );
}

#[test]
fn a_replace_the_undo_space_cannot_take_goes_ahead() {
    let (root, fs, state) = card("for-good");
    state.set_settings(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    let line = paste(&fs, &state, Job::Copy, &["/save.sav", "/game"], "/dest", OnClash::Replace);
    assert_eq!(line, "COPY 2 items 11B: 2 replaced");
    assert_eq!(read(&root, "dest/save.sav"), "new");
    assert!(root.join("dest/game/data.bin").exists() && !root.join("dest/game/old.bin").exists());
    assert!(!root.join(&dirs::UNDO[1..]).exists() && undo_of_last(&state).is_none());
}

#[test]
fn a_stopped_replace_leaves_the_old_and_no_spare() {
    let (root, fs, state) = card("stopped");
    std::fs::write(root.join("game/big.bin"), vec![7u8; 1 << 20]).unwrap();
    let fs = Tripwire { inner: fs, state: state.clone(), at: "big.bin" };
    let line = paste(&fs, &state, Job::Copy, &["/game"], "/dest", OnClash::Replace);
    assert!(line.ends_with(": cancelled, 0 files kept"), "{line}");
    assert_eq!(read(&root, "dest/game/old.bin"), "old data");
    assert!(fs.stat(&spare_path("/dest/game")).is_err());
}

#[test]
fn a_copy_into_its_own_folder_keeps_both_or_is_refused() {
    let (root, fs, state) = card("own-folder");
    for refused in [OnClash::Fail, OnClash::Replace] {
        assert!(paste(&fs, &state, Job::Copy, &["/save.sav"], "/", refused).ends_with(": 1 not copied"));
        assert!(has_logged(&state, "COPY save.sav: into itself"));
    }
    assert_eq!(paste(&fs, &state, Job::Copy, &["/save.sav"], "/", OnClash::Skip), "COPY save.sav 0B: 1 skipped");
    let line = paste(&fs, &state, Job::Copy, &["/save.sav", "/game"], "/", OnClash::Rename);
    assert_eq!(line, "COPY 2 items 11B: 2 renamed");
    assert_eq!((read(&root, "save (2).sav"), read(&root, "game (2)/data.bin")), ("new".into(), "new data".into()));
    assert_eq!(read(&root, "save.sav"), "new");
}

#[test]
fn a_move_onto_taken_names_skips_replaces_or_keeps_both_and_comes_back() {
    let (root, fs, state) = card("move");
    assert_eq!(paste(&fs, &state, Job::Move, &["/save.sav"], "/dest", OnClash::Skip), "MOVE save.sav: 1 skipped");
    assert!(root.join("save.sav").exists());
    assert_eq!(paste(&fs, &state, Job::Move, &["/save.sav"], "/dest", OnClash::Rename), "MOVE save.sav: 1 renamed");
    assert!(!root.join("save.sav").exists() && read(&root, "dest/save (2).sav") == "new");
    undo::restore(&fs, &state, undo_of_last(&state).unwrap()).unwrap();
    assert_eq!((read(&root, "save.sav"), read(&root, "dest/save.sav")), ("new".into(), "old".into()));
    assert_eq!(paste(&fs, &state, Job::Move, &["/save.sav"], "/dest", OnClash::Replace), "MOVE save.sav: 1 replaced");
    assert!(!root.join("save.sav").exists() && read(&root, "dest/save.sav") == "new");
    undo::restore(&fs, &state, undo_of_last(&state).unwrap()).unwrap();
    assert_eq!((read(&root, "save.sav"), read(&root, "dest/save.sav")), ("new".into(), "old".into()));
}

#[test]
fn a_move_onto_itself_or_into_itself_keeps_its_refusal() {
    let (root, fs, state) = card("move-itself");
    for on_clash in [OnClash::Skip, OnClash::Replace, OnClash::Rename] {
        assert!(paste(&fs, &state, Job::Move, &["/save.sav"], "/", on_clash).ends_with(": 1 not moved"));
        assert!(paste(&fs, &state, Job::Copy, &["/game"], "/game", on_clash).ends_with(": 1 not copied"));
    }
    assert!(has_logged(&state, "MOVE save.sav: into itself") && has_logged(&state, "COPY game: into itself"));
    assert!(root.join("save.sav").exists() && !root.join("game/game").exists());
}

#[test]
fn a_move_between_storages_skips_or_keeps_both_but_never_replaces() {
    let (root, _, state) = card("across");
    std::fs::create_dir_all(root.join("ctr")).unwrap();
    std::fs::write(root.join("ctr/save.sav"), b"nand").unwrap();
    let nand: Arc<dyn Fs> = Arc::new(HostFs::new(root.join("ctr")).unwrap().on(Storage::CtrNand));
    let console = Storages::new(Arc::new(HostFs::new(&root).unwrap())).with_nand(Some(nand), None).with_nand_writes();
    let line = paste(&console, &state, Job::Move, &["/save.sav"], "/:ctrnand", OnClash::Replace);
    assert_eq!(line, "MOVE save.sav: 1 not moved");
    assert!(has_logged(&state, "MOVE save.sav: exists already"));
    let line = paste(&console, &state, Job::Move, &["/save.sav"], "/:ctrnand", OnClash::Skip);
    assert_eq!(line, "MOVE save.sav: 1 skipped");
    assert_eq!((read(&root, "save.sav"), read(&root, "ctr/save.sav")), ("new".into(), "nand".into()));
    let line = paste(&console, &state, Job::Move, &["/save.sav"], "/:ctrnand", OnClash::Rename);
    assert_eq!(line, "MOVE save.sav: 1 renamed");
    assert!(!root.join("save.sav").exists() && read(&root, "ctr/save (2).sav") == "new");
}
