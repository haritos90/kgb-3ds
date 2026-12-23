//! With undo off, only others' files are asked about.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::files::tripwire::Moment;
use crate::storage::STORE_FILE;
use crate::store::tests::{question, size_undo};

const UNPACK: (&str, &[&str]) = ("extractFile", &["file", "/a.zip", "input", "", "output", "/"]);

/// A card without undo, on which Sample's `files` stand.
fn installed(test: &str, files: &[(&str, &[u8])]) -> Rig {
    installed_at(test, Box::new(|_| None), files)
}

fn installed_at(test: &str, at: Moment, files: &[(&str, &[u8])]) -> Rig {
    let rig = rig_at(test, at);
    size_undo(&rig, 0);
    rig.serve("/a.zip", &zip(files));
    rig.run(&[ARCHIVE, UNPACK, DELETE_ARCHIVE]).unwrap();
    rig
}

fn sample(steps: &[(&str, &[&str])]) -> Order {
    order("Sample", "Sample.zip", steps)
}

/// Runs `order` to a good end, every question answered Yes.
fn asked(rig: &Rig, order: Order) -> Vec<Ask> {
    let (asked, ended) = asked_until(rig, order);
    ended.unwrap();
    asked
}

/// The questions of a run, and how it ended.
fn asked_until(rig: &Rig, order: Order) -> (Vec<Ask>, Result<()>) {
    let follow = rig.start(order);
    let mut asked = Vec::new();
    loop {
        wait("a question or the end", || !matches!(follow.look().phase, Phase::Waiting | Phase::Running));
        if follow.is_ended() {
            return (asked, rig.end(&follow));
        }
        let question = question(&follow);
        assert!(follow.answer(question.number, true));
        asked.push(Ask::clone(&question.ask));
    }
}

fn lost(paths: &[&str]) -> Vec<Ask> {
    vec![Ask::Lost(listed(paths))]
}

#[test]
fn an_update_replaces_and_deletes_its_own_files_unasked() {
    let rig = installed("update-own", &[("s/one", b"1"), ("s/two", b"1"), ("s/three", b"1")]);
    rig.serve("/a.zip", &zip(&[("s/one", b"2"), ("S/Moved", b"2")]));
    let steps = [
        ("deleteFile", &["file", "/s/two"][..]),
        ("move", &["old", "/s/three", "new", "/s/moved"]),
        ARCHIVE,
        UNPACK,
        DELETE_ARCHIVE,
    ];
    assert_eq!(asked(&rig, sample(&steps)), []);
    assert_eq!(rig.card(), ["s/Moved=2", "s/one=2"]);
}

#[test]
fn a_file_no_note_lists_is_asked_about_at_an_update() {
    let rig = installed("update-foreign", &[("s/one", b"1")]);
    rig.put("s/two", "mine");
    rig.serve("/a.zip", &zip(&[("s/one", b"2"), ("s/two", b"2")]));
    let steps = [ARCHIVE, UNPACK, DELETE_ARCHIVE];
    assert_eq!(asked(&rig, sample(&steps)), lost(&["/s/two"]));
    // From then on it is the app's.
    assert_eq!(asked(&rig, sample(&steps)), []);
}

#[test]
fn an_own_file_that_a_person_changed_is_asked_about() {
    let rig = installed("update-changed", &[("s/one", b"1"), ("s/two", b"1")]);
    rig.put("s/one", "mine");
    rig.serve("/a.zip", &zip(&[("s/one", b"2"), ("s/two", b"2")]));
    let steps = [ARCHIVE, UNPACK, DELETE_ARCHIVE];
    let follow = rig.start(sample(&steps));
    assert_eq!(answer(&follow, false), Ask::Lost(listed(&["/s/one"])));
    rig.end(&follow).unwrap_err();
    assert_eq!(rig.card(), ["s/one=mine", "s/two=1"]);
    assert_eq!(asked(&rig, sample(&steps)), lost(&["/s/one"]));
    assert_eq!(asked(&rig, sample(&steps)), [], "the run's file is the app's");
    // Undo keeps it without a question.
    rig.put("s/one", "mine");
    size_undo(&rig, 64);
    assert_eq!(asked(&rig, sample(&steps)), []);
    assert!(rig.undone().concat().contains(&"/s/one".into()));
}

#[test]
fn a_file_another_app_placed_since_is_asked_about() {
    let steps = [ARCHIVE, UNPACK, DELETE_ARCHIVE];
    let others = [
        ("update-other-app", order("Other", "Sample.zip", &steps)),
        ("update-other-store", Order { origin: Origin::Added("https://example.org/store".into()), ..sample(&steps) }),
    ];
    for (test, other) in others {
        let rig = installed(test, &[("s/one", b"1"), ("s/two", b"1")]);
        rig.serve("/a.zip", &zip(&[("s/two", b"other")]));
        let is_added = !other.origin.is_signed();
        let others_run = asked(&rig, other);
        if is_added {
            // One question tells whose it is, and of the loss.
            let is_one = matches!(&others_run[..], [Ask::Theirs(theirs)] if (theirs.count, theirs.lost) == (1, 1));
            assert!(is_one, "{others_run:?}");
        } else {
            assert_eq!(others_run, lost(&["/s/two"]), "{test}");
        }
        rig.serve("/a.zip", &zip(&[("s/one", b"2"), ("s/two", b"2")]));
        // Two apps of one store share the file.
        let again = if is_added { lost(&["/s/two"]) } else { Vec::new() };
        assert_eq!(asked(&rig, sample(&steps)), again, "{test}");
    }
}

#[test]
fn a_file_too_many_to_list_is_asked_about() {
    let rig = rig("update-unlisted");
    size_undo(&rig, 0);
    let own = "run\t\tSample\tSample.zip\tv1.0\t2026-05-01\t7\n/\t/big\n#\t9\n";
    let other = "run\t@1\tOther\tother\tv1.0\t2026-05-01\t8\n+\t/other\n>\t/roms\t/big/roms\n";
    rig.put(STORE_FILE.trim_start_matches('/'), &[own, other].concat());
    for path in ["big/a", "big/b", "beside", "mine", "big/roms/a"] {
        rig.put(path, "old");
    }
    rig.serve("/a.zip", &zip(&[("big/a", b"2"), ("beside", b"2")]));
    let steps = [
        ARCHIVE,
        UNPACK,
        DELETE_ARCHIVE,
        ("deleteFile", &["file", "/big/b"][..]),
        ("deleteFile", &["file", "/big/roms/a"]),
        ("move", &["old", "/mine", "new", "/big/mine"]),
        ("deleteFile", &["file", "/big/mine"]),
    ];
    assert_eq!(
        asked(&rig, sample(&steps)),
        [lost(&["/big/a", "/beside"]), lost(&["/big/b"]), lost(&["/big/roms/a"]), lost(&["/big/mine"])].concat()
    );
}

#[test]
fn a_file_moved_onto_an_own_path_is_still_the_persons() {
    let rig = installed("update-moved", &[("s/one", b"1"), ("s/two", b"1")]);
    rig.put("roms/a", "mine");
    rig.put("saves/b", "mine too");
    let steps = [
        ("move", &["old", "/roms/a", "new", "/s/one"][..]),
        ("deleteFile", &["file", "/s/one"]),
        ("deleteFile", &["file", "/s/two"]),
        ("move", &["old", "/saves", "new", "/s/saves"]),
        ("move", &["old", "/s", "new", "/t"]),
        ("deleteFile", &["file", "/t/saves/b"]),
    ];
    assert_eq!(asked(&rig, sample(&steps)), [lost(&["/s/one"]), lost(&["/t/saves/b"])].concat());
}

#[test]
fn a_removed_folder_is_lost_only_with_others_files_inside() {
    for (test, extra, is_lost) in [("update-folder", "s/deep/._x", false), ("update-folder-save", "s/deep/save", true)]
    {
        let rig = installed(test, &[("s/deep/one", b"1"), ("s/two", b"1")]);
        rig.put(extra, "mine");
        // Nothing but its own files goes unasked.
        let of = || vec![Ask::Remove(listed(&["/s"])), Ask::Lost(listed(&["/s"]))];
        let wanted = if is_lost { of() } else { Vec::new() };
        assert_eq!(asked(&rig, sample(&[("rmdir", &["directory", "/s"])])), wanted, "{test}");
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_asked_about() {
    let mut asked_unread = 0;
    for failing in 1..=6 {
        let listings = Arc::new(AtomicUsize::new(usize::MAX / 2));
        let count = listings.clone();
        let at = move |op: Op<'_>| {
            let is_next = matches!(op, Op::List("/s/deep")) && count.fetch_add(1, Ordering::Relaxed) + 1 == failing;
            is_next.then_some(Act::Fail)
        };
        let rig = installed_at("update-unread", Box::new(at), &[("s/deep/one", b"1")]);
        rig.put("s/deep/save", "mine");
        listings.store(0, Ordering::Relaxed);
        let (asked, _) = asked_until(&rig, sample(&[("rmdir", &["directory", "/s"])]));
        let is_asked = asked.contains(&Ask::Lost(listed(&["/s"])));
        assert!(is_asked || rig.root.join("s/deep/save").exists(), "{failing}: {asked:?}");
        asked_unread += usize::from(is_asked);
    }
    assert!(asked_unread > 0);
}

#[test]
fn a_file_is_asked_about_once_a_run() {
    let rig = rig("update-twice");
    size_undo(&rig, 0);
    rig.put("3ds/Sample/a.3dsx", "old");
    rig.serve("/a.3dsx", b"program");
    assert_eq!(asked(&rig, sample(&[DOWNLOAD, DOWNLOAD])), lost(&["/3ds/Sample/a.3dsx"]));
}
