//! Old files go into undo, or after a Yes.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::store::tests::{question, size_undo};

const LARGE: u64 = 65 << 20;
const OVER: (&str, &[&str]) = ("downloadFile", &["file", "https://example.com/x", "output", "/roms/large.3ds"]);
const DELETE: (&str, &[&str]) = ("deleteFile", &["file", "/roms/large.3ds"]);

/// Runs `steps`, answers their one question; returns it.
fn asked(rig: &Rig, steps: &[(&str, &[&str])], is_yes: bool) -> (Ask, Result<()>) {
    let follow = rig.start(order("Sample", "a", steps));
    let ask = answer(&follow, is_yes);
    (ask, rig.end(&follow))
}

fn lost(paths: &[&str]) -> Ask {
    Ask::Lost(listed(paths))
}

#[test]
fn a_file_undo_cannot_keep_goes_only_after_a_yes() {
    let rig = rig("lost");
    size_undo(&rig, 64);
    rig.serve("/x", b"tiny");
    rig.serve("/a.zip", &zip(&[("large.3ds", b"tiny")]));
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/roms/"]);
    let cases: [&[(&str, &[&str])]; 4] = [
        &[OVER],
        &[DELETE],
        &[("move", &["old", "/own", "new", "/roms/large.3ds"])],
        &[ARCHIVE, unpack, DELETE_ARCHIVE],
    ];
    for steps in cases {
        rig.put("own", "own");
        rig.put_sized("roms/large.3ds", LARGE);
        let before = rig.card();
        assert_eq!(asked(&rig, steps, false), (lost(&["/roms/large.3ds"]), Err(Fault::cancelled())), "{steps:?}");
        assert_eq!((rig.card(), rig.undone().len()), (before, 0), "{steps:?}");
        assert_eq!(asked(&rig, steps, true), (lost(&["/roms/large.3ds"]), Ok(())), "{steps:?}");
        assert!(!rig.card().contains(&format!("roms/large.3ds={LARGE} bytes")), "{steps:?}");
        std::fs::remove_dir_all(rig.root.join("3ds/kgb/undo")).ok();
        // Noted, it would be the app's own.
        std::fs::remove_file(rig.root.join(STORE_FILE.trim_start_matches('/'))).ok();
    }
}

#[test]
fn a_removed_folder_undo_cannot_keep_is_asked_about_again() {
    let rig = rig("lost-folder");
    size_undo(&rig, 64);
    rig.put_sized("roms/large.3ds", LARGE);
    let follow = rig.start(order("Sample", "a", &[("rmdir", &["directory", "/roms"])]));
    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/roms"])));
    assert_eq!(answer(&follow, false), lost(&["/roms"]));
    assert_eq!((rig.end(&follow), rig.card().len()), (Err(Fault::cancelled()), 1));
}

#[test]
fn only_what_undo_cannot_keep_is_named() {
    let rig = rig("lost-some");
    size_undo(&rig, 64);
    rig.put("s/a", "small");
    rig.put_sized("s/b", LARGE);
    rig.put("s/c", "small too");
    // Undo keeps no Mac metadata; no one misses it.
    rig.put("s/._a", "mac");
    rig.serve("/a.zip", &zip(&[("s/._a", b"0"), ("s/a", b"1"), ("s/b", b"2"), ("s/c", b"3"), ("s/d", b"4")]));
    let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", "", "output", "/"]), DELETE_ARCHIVE];
    assert_eq!(asked(&rig, &steps, true), (lost(&["/s/b"]), Ok(())));
    assert_eq!(rig.card(), ["s/._a=0", "s/a=1", "s/b=2", "s/c=3", "s/d=4"]);
    assert_eq!(rig.undone(), [["/s/a", "/s/c"]]);
}

#[test]
fn without_undo_each_old_file_is_asked_about() {
    let rig = rig("lost-off");
    size_undo(&rig, 0);
    rig.put("old", "old");
    rig.serve("/x", b"new");
    let made = ("downloadFile", &["file", "https://example.com/x", "output", "/made"][..]);
    // What the run itself made is no loss.
    rig.run(&[made, made]).unwrap();
    assert_eq!(asked(&rig, &[("deleteFile", &["file", "/old"])], false).0, lost(&["/old"]));
    assert_eq!(rig.card(), ["made=new", "old=old"]);
}

#[test]
fn undo_is_promised_only_when_it_can_take_the_file() {
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/app/"]);
    let folder = ("move", &["old", "/app", "new", "/t"][..]);
    let delete = ("deleteFile", &["file", "/t/x"][..]);
    let covered = [ARCHIVE, unpack, DELETE_ARCHIVE, folder];
    // Off, then full, then with room.
    for (test, megabytes, size, has_undo) in [("off", 0, 4, false), ("full", 64, LARGE, false), ("on", 64, 4, true)] {
        for steps in [&covered[..], &[folder, delete]] {
            let rig = rig(&format!("covered-and-moved-{test}-{}", steps.len()));
            size_undo(&rig, megabytes);
            rig.serve("/a.zip", &zip(&[("x", b"new")]));
            rig.put_sized("app/x", size);
            let follow = rig.start_unnamed(order("Sample", "a", steps));
            let Ask::Theirs(asked) = answer(&follow, true) else { panic!("{test}: another question") };
            assert_eq!((asked.count, asked.lost, asked.has_undo), (1, usize::from(!has_undo), has_undo), "{test}");
            // It goes under a name that was not told.
            if !has_undo && steps.len() == 2 {
                assert_eq!(answer(&follow, true), lost(&["/t/x"]), "{test}");
            }
            assert_eq!(rig.end(&follow), Ok(()), "{test}: no other question");
        }
    }
}

#[test]
fn a_file_kept_at_the_end_tells_the_loss_of_the_one_it_covers() {
    let rig = rig("lost-at-the-end");
    size_undo(&rig, 0);
    rig.serve("/x", b"new");
    rig.put("mine", "mine");
    let fetch = ("downloadFile", &["file", "https://example.com/x", "output", "/mine"][..]);
    let ask = ("promptMessage", &["message", "Clean up?", "count", "1"][..]);
    let follow = rig.start_unnamed(order("Sample", "a", &[fetch, ask, ("deleteFile", &["file", "/mine"])]));
    assert!(matches!(answer(&follow, false), Ask::Store { .. }));
    let Ask::Theirs(asked) = answer(&follow, true) else { panic!("another question") };
    assert_eq!((asked.count, asked.lost, asked.has_undo), (1, 1, false));
    assert_eq!((rig.end(&follow), rig.card()), (Ok(()), vec!["mine=new".into()]));
}

#[test]
fn a_run_never_drops_its_own_way_back() {
    let rig = rig("own-undo");
    size_undo(&rig, 64);
    for (path, size) in [("before", 30 << 20), ("one", 40 << 20), ("two", 40 << 20)] {
        rig.put_sized(path, size);
    }
    rig.run(&[("deleteFile", &["file", "/before"])]).unwrap();
    let steps = [("deleteFile", &["file", "/one"][..]), ("deleteFile", &["file", "/two"][..])];
    assert_eq!(asked(&rig, &steps, false), (lost(&["/two"]), Err(Fault::cancelled())));
    assert_eq!((rig.card().len(), rig.undone()), (1, vec![vec!["/one".into()]]), "only the older one left");
    // Once the run ended, the oldest leaves for the next.
    rig.run(&[steps[1]]).unwrap();
    assert_eq!(rig.undone(), [["/two"]]);
}

#[test]
fn a_stated_length_alone_takes_nothing_from_undo() {
    let space = Space { free: 10 << 20, total: 4 << 30 };
    let rig = rig_with("stated-length", HostSystem::default(), Some(space), Box::new(|_| None));
    rig.put_sized("mine", 20 << 20);
    rig.run(&[("deleteFile", &["file", "/mine"])]).unwrap();
    let step = [("downloadFile", &["file", "https://example.com/x", "output", "/x"][..])];
    for (bytes, failure) in [(0, Failure::ConnectionClosed), (5 << 20, Failure::ConnectionClosed)] {
        let site = Site::Body { bytes: vec![1; bytes], length: Some(20 << 20) };
        rig.system.sites.serve(&format!("{SITE}/x"), site);
        assert_eq!((rig.failure(&step), rig.undone().len()), (failure, 1), "{bytes}");
    }
    // More than undo could ever free is refused at once.
    rig.system.sites.serve(&format!("{SITE}/x"), Site::Body { bytes: Vec::new(), length: Some(3 << 30) });
    assert_eq!((rig.failure(&step), rig.undone().len()), (Failure::StorageFull, 1));
}

/// The texts no file below `folder` holds.
fn missing<'a>(folder: &Path, wanted: &[&'a str]) -> Vec<&'a str> {
    fn read(folder: &Path, found: &mut Vec<Vec<u8>>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() { read(&path, found) } else { found.push(std::fs::read(path).unwrap()) }
        }
    }
    let mut found = Vec::new();
    read(folder, &mut found);
    wanted.iter().filter(|text| !found.iter().any(|bytes| bytes == text.as_bytes())).copied().collect()
}

/// Runs every step kind, `act` met at each operation.
fn lose_nothing(test: &str, act: Act) {
    let steps = [
        ("downloadFile", &["file", "https://example.com/x", "output", "/3ds/app.3dsx"][..]),
        ARCHIVE,
        ("extractFile", &["file", "/a.zip", "input", "", "output", "/data/"][..]),
        ("move", &["old", "/m", "new", "/n"][..]),
        ("deleteFile", &["file", "/old.txt"][..]),
        ("rmdir", &["directory", "/gone"][..]),
        ("mkdir", &["directory", "/new/folder"][..]),
        DELETE_ARCHIVE,
    ];
    let old = [
        ("3ds/app.3dsx", "old app"),
        ("data/x", "old x"),
        ("data/y", "old y"),
        ("m", "old m"),
        ("n", "old n"),
        ("old.txt", "old text"),
        ("gone/a", "old gone a"),
        ("gone/b/c", "old gone c"),
    ];
    let texts: Vec<&str> = old.iter().map(|(_, text)| *text).collect();
    for at in 0.. {
        let (seen, is_on) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let caught = Arc::new(Mutex::new(None));
        let (count, on, what) = (seen.clone(), is_on.clone(), caught.clone());
        let moment = move |op: Op| {
            let is_met = on.load(Ordering::Acquire) && count.fetch_add(1, Ordering::AcqRel) == at;
            is_met.then(|| *what.lock().unwrap() = Some(format!("{op:?}"))).map(|()| act)
        };
        let rig = rig_at(test, Box::new(moment));
        old.iter().for_each(|(path, text)| rig.put(path, text));
        rig.serve("/x", b"new app");
        rig.serve("/a.zip", &zip(&[("x", b"new x"), ("y", b"new y"), ("z/z", b"new z")]));
        wait("the queue's start", || rig.installer.is_idle());
        is_on.store(true, Ordering::Release);
        let follow = rig.start(order("Sample", "a", &steps));
        wait("a question or an end", || !matches!(follow.look().phase, Phase::Waiting | Phase::Running));
        while !follow.is_ended() {
            let asked = question(&follow);
            follow.answer(asked.number, matches!(*asked.ask, Ask::Remove(_)));
            wait("the next", || !matches!(follow.look().phase, Phase::Waiting | Phase::Running));
        }
        let ended = rig.end(&follow);
        is_on.store(false, Ordering::Release);
        let what = caught.lock().unwrap().clone();
        assert_eq!(missing(&rig.root, &texts), [""; 0], "{what:?}, ended {ended:?}");
        if what.is_none() {
            assert_eq!(ended, Ok(()));
            break;
        }
    }
}

#[test]
fn no_operation_that_fails_loses_a_file() {
    lose_nothing("fails-anywhere", Act::Fail);
}

#[test]
fn no_cancel_loses_a_file() {
    lose_nothing("cancels-anywhere", Act::Cancel);
}
