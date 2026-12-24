//! The power cut at each write, then a start.

use super::*;
use crate::card::{self, dirs};
use crate::files::tripwire::power_lost_at_write;
use crate::files::{Arrival, Replacing, recover, replace};
use crate::platform::Fs;
use crate::state::{Job as StateJob, Kind, Subject};

const TARGET: &str = "/dest/save.sav";

fn plant(fs: &dyn Fs, path: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs.create(path, Some(bytes.len() as u64))?;
    file.write(bytes)?;
    file.finish()
}

/// Takes `new` in as `upload` does, over an older file.
fn upload(fs: &Snag, state: &Arc<State>) -> std::io::Result<()> {
    let claim = state.claim(TARGET, None, false).unwrap();
    claim.list_part(fs);
    plant(fs, "/dest/.save.sav.kgb-part", b"new")?;
    let active = state.begin(StateJob::new(Kind::Replace, Subject::Path(TARGET.into())), 3, Reach::Anywhere);
    let at = Replacing { fs, card: Some(fs), state, transfer: &active.transfer, moved_from: None };
    replace(&at, TARGET, Arrival::Renamed("/dest/.save.sav.kgb-part"))?;
    claim.unlist_part(fs);
    Ok(())
}

type Run = fn(&Snag, &Arc<State>);

/// Files of `/dest` holding `text`.
fn holding(root: &Path, text: &str) -> Vec<String> {
    left(root).iter().filter_map(|line| line.strip_suffix(&format!("={text}")).map(String::from)).collect()
}

/// What must hold after any cut.
fn check(root: &Path, undo_space: UndoSpace, said: &str) {
    let files = left(root);
    assert!(!files.iter().any(|line| line.starts_with('.')), "{said}: left hidden: {files:?}");
    let target = std::fs::read(root.join("dest/save.sav"));
    assert!(target.is_ok_and(|bytes| bytes == b"old" || bytes == b"new"), "{said}: {files:?}");
    let state = State::new(Settings { undo_space, ..Settings::default() });
    let fs = HostFs::new(root).unwrap();
    assert!(undo::entries(&fs, &state).unwrap().len() <= 1, "{said}");
    for list in ["asides-v1", "parts-v1"] {
        assert!(!root.join("3ds/kgb").join(list).exists(), "{said}: {list}");
    }
}

/// Starts on what is left, cut again at `at`.
fn start(root: &Path, undo_space: UndoSpace, at: usize) {
    let state = State::new(Settings { undo_space, ..Settings::default() });
    let fs = Snag { inner: HostFs::new(root).unwrap(), state: state.clone(), at: power_lost_at_write(at) };
    recover(&fs, &fs, &state);
}

/// Cuts `run` at each write, then each start.
fn cut_everywhere(name: &str, run: Run, undo_space: UndoSpace) {
    for at in 0.. {
        let is_over = {
            let (root, fs, state) = card(name, undo_space, power_lost_at_write(at));
            card::ensure_dirs(&fs.inner, dirs::APP).unwrap();
            run(&fs, &state);
            let is_over = fs.stat("/dest").is_ok();
            start(&root, undo_space, usize::MAX);
            check(&root, undo_space, &format!("{name}, cut at {at}"));
            is_over
        };
        if is_over {
            assert!(at > 5, "{name} made {at} writes");
            break;
        }
        for again in 0..8 {
            let (root, fs, state) = card(name, undo_space, power_lost_at_write(at));
            card::ensure_dirs(&fs.inner, dirs::APP).unwrap();
            run(&fs, &state);
            start(&root, undo_space, again);
            start(&root, undo_space, usize::MAX);
            check(&root, undo_space, &format!("{name}, cut at {at} and {again}"));
        }
    }
}

#[test]
fn no_cut_of_an_upload_loses_both_files_or_hides_one() {
    cut_everywhere("cut-upload", |fs, state| drop(upload(fs, state)), UndoSpace::OFF);
}

#[test]
fn no_cut_of_an_upload_into_undo_loses_both_files_or_hides_one() {
    cut_everywhere("cut-upload-undo", |fs, state| drop(upload(fs, state)), Settings::default().undo_space);
}

#[test]
fn no_cut_of_a_move_loses_both_files_or_hides_one() {
    cut_everywhere("cut-move", |fs, state| drop(paste(fs, state, Job::Move, "/save.sav")), UndoSpace::OFF);
}

#[test]
fn no_cut_of_a_move_into_undo_loses_both_files_or_hides_one() {
    let run: Run = |fs, state| drop(paste(fs, state, Job::Move, "/save.sav"));
    cut_everywhere("cut-move-undo", run, Settings::default().undo_space);
}

#[test]
fn no_cut_of_a_copy_loses_both_files_or_hides_one() {
    cut_everywhere("cut-copy", |fs, state| drop(paste(fs, state, Job::Copy, "/save.sav")), UndoSpace::OFF);
}

#[test]
fn no_cut_of_a_folder_copy_into_undo_hides_a_file() {
    let run: Run = |fs, state| drop(paste(fs, state, Job::Copy, "/game"));
    cut_everywhere("cut-copy-undo", run, Settings::default().undo_space);
}

#[test]
fn an_upload_cut_between_its_two_renames_leaves_both_files() {
    for undo_space in [UndoSpace::OFF, Settings::default().undo_space] {
        let lands = |op: Op| op == Op::Rename("/dest/.save.sav.kgb-part", TARGET);
        let is_off = AtomicBool::new(false);
        let cut: Moment = Box::new(move |op| {
            is_off.fetch_or(lands(op), Ordering::Relaxed);
            is_off.load(Ordering::Relaxed).then_some(Act::Fail)
        });
        let (root, fs, state) = card("cut-between", undo_space, cut);
        card::ensure_dirs(&fs.inner, dirs::APP).unwrap();
        assert!(upload(&fs, &state).is_err());
        assert!(!root.join("dest/save.sav").exists());

        start(&root, undo_space, usize::MAX);

        assert_eq!(holding(&root, "old"), ["save.sav"]);
        assert_eq!(holding(&root, "new"), ["save (2).sav"]);
        assert_eq!(entry_folders(&root), 0);
    }
}
