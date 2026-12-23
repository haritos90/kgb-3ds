//! Copying a `.3dsx` into `/3ds` as a listed writing job.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::config::UndoSpace;
use crate::state::{Finished, JobEnd, Kind};

/// `/apps/tool.3dsx` new and `/3ds/tool.3dsx` older.
fn bench(name: &str, state: &Arc<State>, at: Moment) -> io::Result<(PathBuf, Arc<Installer>)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("apps"))?;
    std::fs::create_dir_all(root.join("3ds"))?;
    std::fs::write(root.join("apps/tool.3dsx"), b"new build")?;
    std::fs::write(root.join("3ds/tool.3dsx"), b"old build")?;
    let fs = Arc::new(Snag { inner: HostFs::new(&root)?, state: state.clone(), at });
    let installer = Installer::start(Arc::new(HostSystem::default()), fs, state.clone())?;
    Ok((root, installer))
}

#[test]
fn a_homebrew_copy_keeps_the_older_one_for_undo() {
    let state = State::new(Settings::default());
    let (root, installer) = bench("homebrew-undo", &state, Box::new(|_| None)).unwrap();
    card::ensure_dirs(installer.fs.as_ref(), dirs::APP).unwrap();
    assert_eq!(installer.loses_homebrew("/apps/tool.3dsx").unwrap(), None);
    installer.place_homebrew("/apps/tool.3dsx").unwrap();
    assert_eq!(std::fs::read(root.join("3ds/tool.3dsx")).unwrap(), b"new build");
    let entries = undo::entries(installer.fs.as_ref(), &state).unwrap();
    assert_eq!(entries.len(), 1);
    undo::restore(installer.fs.as_ref(), &state, entries[0].id).unwrap();
    assert_eq!(std::fs::read(root.join("3ds/tool.3dsx")).unwrap(), b"old build");
    installer.stop();
}

#[test]
fn a_homebrew_copy_names_the_program_undo_cannot_keep() {
    let state = State::new(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    let (root, installer) = bench("homebrew-lost", &state, Box::new(|_| None)).unwrap();
    let loses = |source: &str| installer.loses_homebrew(source).unwrap();
    assert_eq!(loses("/apps/tool.3dsx").as_deref(), Some("/3ds/tool.3dsx"));
    assert_eq!((loses("/apps/other.3dsx"), loses("/3ds/TOOL.3DSX")), (None, None));
    std::fs::create_dir_all(root.join("3ds/tool")).unwrap();
    std::fs::write(root.join("3ds/tool/tool.3dsx"), b"in its folder").unwrap();
    assert_eq!(loses("/apps/tool.3dsx").as_deref(), Some("/3ds/tool/tool.3dsx"));
    let limit = UndoSpace::ALL[1];
    state.set_settings(Settings { undo_space: limit, ..Settings::default() });
    assert_eq!(loses("/apps/tool.3dsx"), None);
    std::fs::File::create(root.join("3ds/tool/tool.3dsx")).unwrap().set_len(limit.bytes() + 1).unwrap();
    assert_eq!(loses("/apps/tool.3dsx").as_deref(), Some("/3ds/tool/tool.3dsx"));
    installer.stop();
}

#[test]
fn a_homebrew_copy_is_listed_as_writing_and_ends_done() {
    let state = State::new(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    let (saw_copy, saw_drop, all_listed) =
        (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));
    let (copy_flag, drop_flag, listed_flag, watched) =
        (saw_copy.clone(), saw_drop.clone(), all_listed.clone(), state.clone());
    let expected = state::Job::new(Kind::Copy, Subject::Path("/apps/tool.3dsx".into()));
    let job = expected.clone();
    let at: Moment = Box::new(move |op| {
        let hit = match op {
            Op::Create("/3ds/.tool.3dsx.kgb-copy") => Some(&copy_flag),
            Op::Remove("/3ds/.tool.3dsx.kgb-old") => Some(&drop_flag),
            _ => None,
        };
        if let Some(flag) = hit {
            flag.store(true, Ordering::Relaxed);
            let rows = watched.transfers();
            let valid = watched.is_writing()
                && rows.len() == 1
                && *rows[0].job() == job
                && !rows[0].is_console_only()
                && rows[0].total() == 9;
            if !valid {
                listed_flag.store(false, Ordering::Relaxed);
            }
        }
        None
    });
    let (root, installer) = bench("homebrew-listed", &state, at).unwrap();
    assert_eq!(installer.place_homebrew("/apps/tool.3dsx").unwrap(), "/3ds/tool.3dsx");
    assert!(saw_copy.load(Ordering::Relaxed) && saw_drop.load(Ordering::Relaxed));
    assert!(all_listed.load(Ordering::Relaxed));
    assert!(!state.is_writing() && state.transfers().is_empty());
    assert_eq!(std::fs::read(root.join("3ds/tool.3dsx")).unwrap(), b"new build");
    let finished = state.finished();
    assert!(matches!(
        finished.as_slice(),
        [Finished::Job(ended)] if ended.job == expected && ended.end == JobEnd::Done && ended.done == 9 && ended.total == 9
    ));
    installer.stop();
}

#[test]
fn a_homebrew_copy_can_be_cancelled_and_keeps_the_older_one() {
    let state = State::new(Settings::default());
    let cancel_copy: Moment = Box::new(|op| (op == Op::Create("/3ds/.tool.3dsx.kgb-copy")).then_some(Act::Cancel));
    let (root, installer) = bench("homebrew-cancel", &state, cancel_copy).unwrap();
    let fault = installer.place_homebrew("/apps/tool.3dsx").unwrap_err();
    assert!(fault.is_cancelled(), "{fault:?}");
    assert!(!state.is_writing() && state.transfers().is_empty());
    assert_eq!(std::fs::read(root.join("3ds/tool.3dsx")).unwrap(), b"old build");
    assert!(!root.join("3ds/.tool.3dsx.kgb-copy").exists());
    let finished = state.finished();
    assert!(matches!(finished.as_slice(), [Finished::Job(ended)] if ended.end == JobEnd::Cancelled));
    installer.stop();
}

#[test]
fn a_homebrew_copy_refuses_a_claimed_target_without_changing_it() {
    let state = State::new(Settings::default());
    let (root, installer) = bench("homebrew-claimed", &state, Box::new(|_| None)).unwrap();
    let _claim = state.claim("/3ds/tool.3dsx", None, false).unwrap();

    let fault = installer.place_homebrew("/apps/tool.3dsx").unwrap_err();
    assert_eq!(fault.failure, Failure::UploadRunning);
    assert_eq!(std::fs::read(root.join("3ds/tool.3dsx")).unwrap(), b"old build");
    assert!(state.finished().is_empty());
    installer.stop();
}

#[test]
fn a_homebrew_copy_rejects_same_target_ignoring_case() {
    let state = State::new(Settings::default());
    let (_, installer) = bench("homebrew-same-case", &state, Box::new(|_| None)).unwrap();

    for source in ["/3DS/TOOL.3DSX", "/3ds/TOOL.3DSX"] {
        let fault = installer.place_homebrew(source).unwrap_err();
        assert_eq!(fault.failure, Failure::AlreadyInPlace, "{source}");
    }
    assert!(state.finished().is_empty());
    installer.stop();
}

#[test]
fn a_homebrew_copy_maps_io_error_after_cancel_to_cancelled() {
    let state = State::new(Settings::default());
    let watched = state.clone();
    let cancel_and_fail: Moment = Box::new(move |op| {
        if op == Op::Create("/3ds/.tool.3dsx.kgb-copy") {
            watched.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
            return Some(Act::Fail);
        }
        None
    });
    let (root, installer) = bench("homebrew-cancel-race", &state, cancel_and_fail).unwrap();

    let fault = installer.place_homebrew("/apps/tool.3dsx").unwrap_err();
    assert!(fault.is_cancelled(), "{fault:?}");
    assert_eq!(std::fs::read(root.join("3ds/tool.3dsx")).unwrap(), b"old build");
    let finished = state.finished();
    assert!(matches!(finished.as_slice(), [Finished::Job(ended)] if ended.end == JobEnd::Cancelled));
    let cancelled_note = state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|line| {
            let text = line.text(lang::Language::DEFAULT.locale());
            text.starts_with("COPY tool.3dsx ") && text.contains(": cancelled")
        })
    });
    assert!(cancelled_note);
    installer.stop();
}
