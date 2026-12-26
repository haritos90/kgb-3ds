//! What each step does, how it fails, what stays.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use super::super::tests::{Rig, SITE, TITLE, answer, listed, once, order, rig, rig_at, rig_with, wait};
use super::*;
use crate::archive::members::tests::zip;
use crate::files::tripwire::{Act, Op};
use crate::host::{HostSystem, Site};
use crate::install::test_cia;
use crate::platform::Space;
use crate::state::Counter;
use crate::store::follow::Phase;
use crate::store::note::{Moved, Origin};
use crate::store::removal::Removal;

mod guarded;
mod hostile;
mod losses;
mod moves;
mod program;
mod questions;
mod releases;
mod theirs;
mod unfinished;
mod unsigned;
mod updates;

const DOWNLOAD: (&str, &[&str]) =
    ("downloadFile", &["file", "https://example.com/a.3dsx", "output", "%3DSX%/Sample/a.3dsx"]);
const ARCHIVE: (&str, &[&str]) = ("downloadFile", &["file", "https://example.com/a.zip", "output", "/a.zip"]);
const DELETE_ARCHIVE: (&str, &[&str]) = ("deleteFile", &["file", "/a.zip"]);

/// A step that extracts what `input` finds to `output`.
fn extract<'a>(fields: &'a [&'a str; 6]) -> (&'a str, &'a [&'a str]) {
    ("extractFile", fields)
}

/// What removing Sample would take.
fn removal(rig: &Rig) -> Removal {
    let noted = rig.store.noted().unwrap();
    Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &noted, &Origin::Table, "Sample").unwrap()
}

/// Its files, and whether each replaced a foreign one.
fn leaving(removal: &Removal) -> Vec<(&str, bool)> {
    removal.files.iter().map(|file| (file.path.as_str(), file.is_replaced)).collect()
}

fn moved(from: &str, to: &str) -> Moved {
    Moved { from: from.into(), to: to.into() }
}

/// The newest note's files and folders, marked.
fn noted(rig: &Rig) -> Vec<String> {
    let runs = rig.store.noted().unwrap().installed;
    let Some(run) = runs.first() else { return Vec::new() };
    let file = |file: &super::super::note::File| format!("{}{}", if file.is_replaced { '*' } else { '+' }, file.path);
    let folders = run.placed.folders().map(|folder| format!("{folder}/"));
    run.placed.files().map(file).chain(folders).collect()
}

#[test]
fn a_download_lands_whole_and_is_noted() {
    let rig = rig("download");
    rig.serve("/a.3dsx", b"program");
    rig.run(&[DOWNLOAD]).unwrap();
    assert_eq!(rig.card(), ["3ds/Sample/a.3dsx=program"]);
    let runs = rig.store.noted().unwrap().installed;
    let run = &runs[0];
    assert_eq!((run.app.as_str(), run.script.as_str()), ("Sample", "Sample.zip"));
    assert_eq!((run.version.as_str(), run.released.as_str()), ("v1.0", "2026-05-01"));
    assert!(run.when > 0 && run.placed.titles().next().is_none());
    assert_eq!(noted(&rig), ["+/3ds/Sample/a.3dsx", "/3ds/Sample/"]);
    assert_eq!(rig.undone(), [[""; 0]; 0]);
    let row = rig.state.finished_installs().pop().unwrap();
    assert_eq!((row.name.as_str(), row.size, row.failure), ("Sample", 7, None));
}

#[test]
fn a_download_over_a_file_keeps_the_old_for_undo() {
    let rig = rig("download-over");
    rig.put("3ds/Sample/A.3dsx", "older");
    rig.serve("/a.3dsx", b"program");
    rig.run(&[DOWNLOAD]).unwrap();
    assert_eq!(rig.card(), ["3ds/Sample/a.3dsx=program"]);
    assert_eq!(rig.undone(), [["/3ds/Sample/a.3dsx"]]);
    assert_eq!(noted(&rig), ["*/3ds/Sample/a.3dsx"]);
}

#[test]
fn a_failed_download_leaves_the_old_file_and_no_part() {
    let rig = rig("download-fails");
    rig.put("3ds/Sample/a.3dsx", "older");
    let cut = Site::Body { bytes: b"prog".to_vec(), length: Some(7) };
    let empty = Site::Body { bytes: Vec::new(), length: Some(0) };
    let cases = [(cut, Failure::ConnectionClosed), (empty, Failure::InvalidReply)];
    for (site, failure) in cases {
        rig.system.sites.serve(&format!("{SITE}/a.3dsx"), site);
        assert_eq!(rig.failure(&[DOWNLOAD]), failure);
        assert_eq!(rig.card(), ["3ds/Sample/a.3dsx=older"], "{failure:?}");
    }
    assert_eq!(
        rig.failure(&[("downloadFile", &["file", "https://example.com/none", "output", "/b"])]),
        Failure::SiteMissing
    );
    assert_eq!((rig.card().len(), rig.undone().len(), noted(&rig).len()), (1, 0, 0));
    assert_eq!(rig.state.finished_installs().pop().unwrap().failure.unwrap().failure, Failure::SiteMissing);
}

#[test]
fn a_download_needs_room_on_the_card() {
    let space = Space { free: (4 << 20) + 6, total: 1 << 30 };
    let made = Arc::new(Counter::new(0));
    let counted = made.clone();
    let count = move |op: Op| {
        counted.add(u64::from(matches!(op, Op::Create(path) if path.starts_with("/3ds/kgb/queue/"))));
        None
    };
    let rig = rig_with("download-room", HostSystem::default(), Some(space), Box::new(count));
    rig.serve("/a.3dsx", b"program");
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::StorageFull);
    assert_eq!(made.get(), 0, "a file too large is not begun");
    // Without a stated length, the room itself is the bound.
    rig.system.sites.serve(&format!("{SITE}/a.3dsx"), Site::Body { bytes: b"program".to_vec(), length: None });
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::StorageFull);
    rig.system.sites.serve(&format!("{SITE}/a.3dsx"), Site::Body { bytes: b"progra".to_vec(), length: None });
    assert_eq!(rig.run(&[DOWNLOAD]), Ok(()));
}

#[test]
fn a_file_past_the_cards_limit_is_refused() {
    let space = Space { free: 1 << 40, total: 1 << 40 };
    let rig = rig_with("download-fat", HostSystem::default(), Some(space), Box::new(|_| None));
    rig.system.sites.serve(&format!("{SITE}/a.3dsx"), Site::Body { bytes: b"program".to_vec(), length: Some(1 << 32) });
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::FatLimit);
}

#[test]
fn a_file_whose_delete_is_passed_over_stays() {
    let rig = rig("scratch-stays");
    rig.serve("/a.zip", b"kept");
    rig.run(&[ARCHIVE, ("skip", &["count", "1"]), DELETE_ARCHIVE]).unwrap();
    assert_eq!((rig.card(), noted(&rig)), (vec!["a.zip=kept".into()], vec!["+/a.zip".into()]));
}

#[test]
fn a_package_made_to_be_deleted_never_reaches_the_card_root() {
    let bytes = test_cia(TITLE);
    let rig = rig_at(
        "scratch-cia",
        Box::new(|op| match op {
            Op::Create(path) | Op::Rename(_, path) if path.starts_with("/Sample") => Some(Act::Fail),
            _ => None,
        }),
    );
    // The card has a file of that name.
    rig.put("Sample.cia", "own");
    rig.serve("/Sample.cia", &bytes);
    rig.run(&[
        ("downloadFile", &["file", "https://example.com/Sample.cia", "output", "/Sample.cia"]),
        ("installCia", &["file", "/Sample.cia"]),
        ("deleteFile", &["file", "/Sample.cia"]),
    ])
    .unwrap();
    assert_eq!((rig.card(), rig.titles()), (vec!["Sample.cia=own".into()], vec![TITLE]));
    assert!(rig.store.noted().unwrap().installed[0].placed.titles().eq([TITLE]));
    assert!(rig.undone().is_empty() && noted(&rig).is_empty());
}

#[test]
fn an_archive_is_unpacked_and_never_reaches_the_card_root() {
    let rig = rig_at(
        "scratch-zip",
        Box::new(|op| match op {
            Op::Create(path) | Op::Rename(_, path) if path == "/a.zip" => Some(Act::Fail),
            _ => None,
        }),
    );
    rig.put("config/kept.txt", "own");
    rig.put("boot.firm", "older firm");
    let pack = zip(&[("boot.firm", b"new firm"), ("config/", b""), ("config/a/b.txt", b"b"), ("read me.txt", b"-")]);
    rig.serve("/a.zip", &pack);
    let steps = [
        ARCHIVE,
        extract(&["file", "/a.zip", "input", "^boot.firm", "output", "/boot.firm"]),
        extract(&["file", "/a.zip", "input", "^config", "output", "/config"]),
        DELETE_ARCHIVE,
    ];
    assert_eq!(order("a", "b", &steps).plan.guarded(), ["/boot.firm"]);
    rig.run(&steps).unwrap();
    assert_eq!(rig.card(), ["boot.firm=new firm", "config/a/b.txt=b", "config/kept.txt=own"]);
    assert_eq!(rig.undone(), [["/boot.firm"]]);
    assert_eq!(noted(&rig), ["*/boot.firm", "+/config/a/b.txt", "/config/a/"]);
}

#[test]
fn a_member_installed_and_deleted_is_scratch_too() {
    let rig = rig("scratch-member");
    rig.serve("/a.zip", &zip(&[("Sample.cia", &test_cia(TITLE)), ("notes.txt", b"n")]));
    rig.run(&[
        ARCHIVE,
        extract(&["file", "/a.zip", "input", "", "output", "/"]),
        ("installCia", &["file", "/Sample.cia"]),
        ("deleteFile", &["file", "/Sample.cia"]),
        DELETE_ARCHIVE,
    ])
    .unwrap();
    assert_eq!((rig.card(), rig.titles()), (vec!["notes.txt=n".into()], vec![TITLE]));
}

#[test]
fn an_extraction_replaces_files_as_one_change() {
    let rig = rig("extract-over");
    rig.put("3ds/Sample/one", "old 1");
    rig.put("3ds/Sample/two", "old 2");
    rig.serve("/a.zip", &zip(&[("s/one", b"new 1"), ("s/two", b"new 2"), ("s/new", b"3")]));
    rig.run(&[ARCHIVE, extract(&["file", "/a.zip", "input", "^s", "output", "/3ds/Sample"]), DELETE_ARCHIVE]).unwrap();
    assert_eq!(rig.card(), ["3ds/Sample/new=3", "3ds/Sample/one=new 1", "3ds/Sample/two=new 2"]);
    assert_eq!(rig.undone(), [["/3ds/Sample/one", "/3ds/Sample/two"]]);
    assert_eq!(noted(&rig), ["+/3ds/Sample/new", "*/3ds/Sample/one", "*/3ds/Sample/two"]);
    let entry = undo_entry(&rig);
    undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
    assert!(rig.card().contains(&"3ds/Sample/one=old 1".into()), "{:?}", rig.card());
}

fn undo_entry(rig: &Rig) -> u32 {
    undo::entries(rig.fs.as_ref(), &rig.state).unwrap()[0].id
}

#[test]
fn the_last_of_two_members_for_one_path_stays() {
    let rig = rig("extract-twice");
    rig.serve("/a.zip", &zip(&[("a/x", b"first"), ("b/X", b"second"), ("b/y", b"y")]));
    rig.run(&[ARCHIVE, extract(&["file", "/a.zip", "input", "^[ab]", "output", "/s"]), DELETE_ARCHIVE]).unwrap();
    assert_eq!((rig.card(), rig.undone().len()), (vec!["s/X=second".into(), "s/y=y".into()], 0));
}

#[test]
fn a_damaged_archive_changes_nothing() {
    let rig = rig("extract-damaged");
    rig.put("s/one", "old");
    let mut bytes = zip(&[("s/one", b"new one"), ("s/two", b"new two")]);
    let at = bytes.windows(7).position(|part| part == b"new two").unwrap();
    bytes[at] ^= 1;
    rig.serve("/a.zip", &bytes);
    let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", "", "output", "/"]), DELETE_ARCHIVE];
    assert_eq!(rig.failure(&steps), Failure::ArchiveChecksum);
    assert_eq!((rig.card(), rig.undone().len()), (vec!["s/one=old".into()], 0));
    // A folder at a file's path.
    rig.serve("/a.zip", &zip(&[("one", b"1")]));
    rig.put("d/one/in", "x");
    let onto = [ARCHIVE, extract(&["file", "/a.zip", "input", "", "output", "/d/"]), DELETE_ARCHIVE];
    assert_eq!(rig.failure(&onto), Failure::DestinationIsFolder);
    let other = ("downloadFile", &["file", "https://example.com/a.zip", "output", "/a.txt"][..]);
    let unnamed = [other, extract(&["file", "/a.txt", "input", "", "output", "/"])];
    assert_eq!(rig.failure(&unnamed), Failure::NotAnArchive);
}

#[test]
fn a_script_that_finds_nothing_to_place_fails() {
    let rig = rig("extract-nothing");
    rig.serve("/a.zip", &zip(&[("one", b"1")]));
    let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", "^two", "output", "/two"]), DELETE_ARCHIVE];
    assert_eq!(rig.failure(&steps), Failure::NothingExtracted);
    // Another pattern may fit the same archive.
    let steps = [steps[0], steps[1], extract(&["file", "/a.zip", "input", "^one", "output", "/one"]), DELETE_ARCHIVE];
    assert_eq!((rig.run(&steps), rig.card()), (Ok(()), vec!["one=1".into()]));
}

#[test]
fn an_archive_without_its_part_leaves_the_run_unfinished() {
    let rig = rig("extract-part-missing");
    rig.serve("/a.3dsx", b"program");
    rig.serve("/a.zip", &zip(&[("Data-v2/one", b"1")]));
    let program = ("downloadFile", &["file", "https://example.com/a.3dsx", "output", "/a.3dsx"][..]);
    let data = extract(&["file", "/a.zip", "input", "^data/", "output", "/data/"]);
    assert_eq!(rig.failure(&[program, ARCHIVE, data, DELETE_ARCHIVE]), Failure::NothingExtracted);
    let noted = rig.store.noted().unwrap();
    assert_eq!((noted.installed.len(), noted.all().count(), rig.card()), (0, 1, vec!["a.3dsx=program".into()]));
}

#[test]
fn a_package_that_does_not_install_ends_the_script() {
    let rig = rig("install-refused");
    rig.serve("/Sample.cia", b"no package at all, only some text of a page");
    let steps: [(&str, &[&str]); 4] = [
        ("downloadFile", &["file", "https://example.com/Sample.cia", "output", "/Sample.cia"]),
        ("installCia", &["file", "/Sample.cia"]),
        ("deleteFile", &["file", "/Sample.cia"]),
        ("mkdir", &["directory", "/after"]),
    ];
    assert_eq!(rig.failure(&steps), Failure::InvalidCiaHeader);
    assert_eq!((rig.card().len(), rig.titles().len(), noted(&rig).len()), (0, 0, 0));
    let missing = rig.run(&steps[1..]).unwrap_err();
    assert_eq!((missing.failure, missing.detail.as_deref()), (Failure::NotFound, Some("/Sample.cia")));
}

#[test]
fn a_delete_goes_to_undo_and_needs_its_file() {
    let rig = rig("delete");
    rig.put("old.txt", "old");
    rig.put("folder/in", "x");
    rig.run(&[("deleteFile", &["file", "/old.txt"])]).unwrap();
    assert_eq!((rig.card(), rig.undone()), (vec!["folder/in=x".into()], vec![vec!["/old.txt".into()]]));
    let steps: [(&str, &[&str]); 2] = [("deleteFile", &["file", "/old.txt"]), ("mkdir", &["directory", "/after"])];
    let missing = rig.run(&steps).unwrap_err();
    assert_eq!((missing.failure, missing.detail.as_deref()), (Failure::NotFound, Some("/old.txt")));
    assert_eq!(rig.failure(&[("deleteFile", &["file", "/folder"])]), Failure::NotAFile);
    assert_eq!(rig.card(), ["folder/in=x"]);
}

#[test]
fn a_move_takes_a_file_along_and_keeps_what_it_covers() {
    let rig = rig("move");
    rig.put("s/a", "moved");
    rig.put("t/deep/a", "covered");
    rig.run(&[("move", &["old", "/s/a", "new", "/t/deep/a"])]).unwrap();
    assert_eq!(rig.card(), ["s/", "t/deep/a=moved"]);
    assert_eq!(rig.undone().concat(), ["/t/deep/a", "/s/a"]);
    assert_eq!(rig.failure(&[("move", &["old", "/s/a", "new", "/b"])]), Failure::NotFound);
    assert_eq!(rig.failure(&[("move", &["old", "/t/deep/a", "new", "/s"])]), Failure::DestinationExists);
    assert_eq!(rig.failure(&[("move", &["old", "/t", "new", "/t/deep/b"])]), Failure::IntoItself);
    assert_eq!(rig.card(), ["s/", "t/deep/a=moved"]);
}

#[test]
fn a_move_of_what_the_script_made_is_noted_where_it_lands() {
    let rig = rig("move-made");
    rig.serve("/a.zip", &zip(&[("s/a.3dsx", b"program"), ("s/data", b"d")]));
    rig.run(&[
        ARCHIVE,
        extract(&["file", "/a.zip", "input", "^s/", "output", "/3ds/Sample/"]),
        ("move", &["old", "/3ds/Sample/a.3dsx", "new", "%3DSX%/a.3dsx"]),
        // A scratch file moved is one no more.
        ("move", &["old", "/a.zip", "new", "/kept.zip"]),
    ])
    .unwrap();
    assert_eq!(noted(&rig), ["+/3ds/a.3dsx", "+/3ds/Sample/data", "+/kept.zip", "/3ds/Sample/"]);
    assert_eq!((rig.card().len(), rig.undone().len()), (3, 0));
}

#[test]
fn a_moved_scratch_file_lands_and_its_old_path_is_no_ones() {
    let rig = rig("move-scratch");
    rig.put("a.zip", "own");
    rig.serve("/a.zip", b"bytes");
    let steps = [ARCHIVE, ("move", &["old", "/a.zip", "new", "/b.zip"][..]), DELETE_ARCHIVE];
    // The download has moved; the card's file is another.
    assert_eq!(rig.failure(&steps), Failure::NotFound);
    assert_eq!((rig.card(), rig.undone().len()), (vec!["a.zip=own".into(), "b.zip=bytes".into()], 0));
}

#[test]
fn folders_are_made_with_what_leads_to_them() {
    let rig = rig("mkdir");
    rig.put("taken", "file");
    let made: (&str, &[&str]) = ("mkdir", &["directory", "/a/b/"]);
    rig.run(&[made]).unwrap();
    rig.run(&[made]).unwrap();
    assert_eq!(rig.card(), ["a/b/", "taken=file"]);
    assert_eq!(rig.failure(&[("mkdir", &["directory", "/taken/b"])]), Failure::NotAFolder);
}

#[test]
fn a_later_step_failing_leaves_what_the_earlier_ones_did() {
    let rig = rig("fails-late");
    rig.serve("/a.3dsx", b"program");
    assert_eq!(rig.failure(&[DOWNLOAD, ("installCia", &["file", "/none.cia"])]), Failure::NotFound);
    assert_eq!(rig.card(), ["3ds/Sample/a.3dsx=program"]);
    assert!(rig.store.noted().unwrap().installed.is_empty());
}

#[test]
fn a_cancel_leaves_nothing_half_done() {
    // While a download is written, and while members are.
    for (test, name) in [("cancel-download", "-a.zip"), ("cancel-extract", "/1")] {
        let rig = rig_at(
            test,
            once(
                Act::Cancel,
                move |op| matches!(op, Op::Create(path) if path.starts_with("/3ds/kgb/queue/") && path.ends_with(name)),
            ),
        );
        rig.put("s/one", "old");
        rig.serve("/a.zip", &zip(&[("s/one", b"new one"), ("s/two", b"new two")]));
        let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", "", "output", "/"]), DELETE_ARCHIVE];
        assert_eq!(rig.run(&steps), Err(Fault::cancelled()), "{test}");
        assert_eq!((rig.card(), rig.undone().len()), (vec!["s/one=old".into()], 0), "{test}");
        assert!(rig.state.finished_installs().pop().unwrap().failure.unwrap().is_cancelled());
    }
}

#[test]
fn a_cancel_stops_a_download_that_stands_still() {
    let rig = rig("cancel-waits");
    let go = Arc::default();
    rig.system.sites.serve(&format!("{SITE}/a.3dsx"), Site::Paused { bytes: vec![1; 200_000], at: 100_000, go });
    let follow = rig.start(order("Sample", "a", &[DOWNLOAD]));
    wait("the first bytes", || follow.look().done > 0 || follow.look().total == 200_000);
    let look = follow.look();
    assert_eq!((look.phase, look.step, look.steps, look.total), (Phase::Running, 1, 1, 200_000));
    follow.cancel();
    assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
    assert!(rig.card().is_empty() && rig.aside().is_empty());
}

#[test]
fn a_cancel_stops_a_release_lookup_midway() {
    let rig = rig("cancel-lookup");
    let answer = "https://api.github.com/repos/sample/app/releases/latest";
    let bytes = format!("{{\"body\":\"{}\"}}", "x".repeat(50_000)).into_bytes();
    rig.system.sites.serve(answer, Site::Paused { bytes, at: 20_000, go: Arc::default() });
    let step = ("downloadRelease", &["repo", "sample/app", "file", "a.3dsx", "output", "/a.3dsx"][..]);
    let follow = rig.start(order("Sample", "a", &[step]));
    wait("the question to GitHub", || !rig.system.sites.asked().is_empty());
    follow.cancel();
    assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
}

#[test]
fn a_cancel_while_files_land_waits_for_the_step() {
    let rig = rig_at("cancel-lands", once(Act::Cancel, |op| matches!(op, Op::Rename(_, "/s/one"))));
    rig.serve("/a.zip", &zip(&[("s/one", b"1"), ("s/two", b"2")]));
    let steps = [ARCHIVE, extract(&["file", "/a.zip", "input", "", "output", "/"]), DELETE_ARCHIVE];
    assert_eq!(rig.run(&steps), Err(Fault::cancelled()));
    assert_eq!(rig.card(), ["s/one=1", "s/two=2"], "one step lands whole");
}

#[test]
fn a_cancel_during_a_change_stops_before_the_next_step() {
    const AFTER: (&str, &[&str]) = ("mkdir", &["directory", "/after"]);
    let cases: [(&[&str], &[&str]); 2] =
        [(&["deleteFile", "file", "/a"], &["s/b=2"]), (&["move", "old", "/a", "new", "/c"], &["c=1", "s/b=2"])];
    for (step, left) in cases {
        let name = step[0];
        let rig = rig_at(&format!("cancel-{name}"), once(Act::Cancel, |op| matches!(op, Op::Rename("/a", _))));
        rig.put("a", "1");
        rig.put("s/b", "2");
        assert_eq!(rig.run(&[(name, &step[1..]), AFTER]), Err(Fault::cancelled()), "{name}");
        assert_eq!(rig.card(), left, "{name}");
    }
}

#[test]
fn a_cancel_outranks_a_failure_beside_it() {
    let rig = rig_at("cancel-outranks", once(Act::Cancel, |op| matches!(op, Op::Stat("/none"))));
    let steps: [(&str, &[&str]); 1] = [("deleteFile", &["file", "/none"])];
    assert_eq!(rig.run(&steps), Err(Fault::cancelled()));
    assert_eq!(rig.failure(&steps), Failure::NotFound);
}

#[test]
fn a_cancel_during_an_install_leaves_no_title_and_no_file() {
    let opens = |op: Op| matches!(op, Op::Open(path) if path.starts_with("/3ds/kgb/queue/"));
    let rig = rig_at("cancel-package", once(Act::Cancel, opens));
    rig.serve("/Sample.cia", &test_cia(TITLE));
    let steps: [(&str, &[&str]); 3] = [
        ("downloadFile", &["file", "https://example.com/Sample.cia", "output", "/Sample.cia"]),
        ("installCia", &["file", "/Sample.cia"]),
        ("deleteFile", &["file", "/Sample.cia"]),
    ];
    assert_eq!(rig.run(&steps), Err(Fault::cancelled()));
    assert!(rig.titles().is_empty() && rig.card().is_empty());
    assert_eq!((rig.run(&steps), rig.titles()), (Ok(()), vec![TITLE]), "the next run installs it");
}

#[test]
fn a_file_that_cannot_land_leaves_the_old_one() {
    let rig = rig_at(
        "land-fails",
        once(
            Act::Fail,
            |op| matches!(op, Op::Rename(from, "/3ds/Sample/a.3dsx") if from.starts_with("/3ds/kgb/queue")),
        ),
    );
    rig.put("3ds/Sample/a.3dsx", "older");
    rig.serve("/a.3dsx", b"program");
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::AccessDenied);
    assert_eq!((rig.card(), rig.undone().len()), (vec!["3ds/Sample/a.3dsx=older".into()], 0));
}

#[test]
fn an_upload_to_a_steps_path_stops_it() {
    let rig = rig("claimed");
    rig.serve("/a.3dsx", b"program");
    let claim = rig.state.claim("/3ds/sample/a.3dsx", None, false).unwrap();
    assert_eq!(rig.failure(&[DOWNLOAD]), Failure::UploadRunning);
    drop(claim);
    assert_eq!(rig.run(&[DOWNLOAD]), Ok(()));
}
