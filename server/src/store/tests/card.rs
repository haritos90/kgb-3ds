//! What installs note and removals take.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::archive::members::tests::zip;
use crate::card::dirs;
use crate::storage::STORE_FILE;

const ARCHIVE: Line<'static> = ("downloadFile", &["file", "https://example.com/a.zip", "output", "/a.zip"]);
const UNPACK: Line<'static> = ("extractFile", &["file", "/a.zip", "input", "", "output", "/"]);
const DELETE_ARCHIVE: Line<'static> = ("deleteFile", &["file", "/a.zip"]);
const PACKAGE: [Line<'static>; 3] = [
    ("downloadFile", &["file", "https://example.com/a.cia", "output", "/a.cia"]),
    ("installCia", &["file", "/a.cia"]),
    ("deleteFile", &["file", "/a.cia"]),
];

/// Installs `members` as `script` of the app `Sample`.
fn install(rig: &Rig, script: &str, members: &[(&str, &[u8])]) {
    install_release(rig, script, "v1.0", members);
}

/// The same, at the release `version`.
fn install_release(rig: &Rig, script: &str, version: &str, members: &[(&str, &[u8])]) {
    rig.serve("/a.zip", &zip(members));
    let lines = [ARCHIVE, UNPACK, DELETE_ARCHIVE];
    let follow = rig.start(Order { version: version.into(), ..order("Sample", script, &lines) });
    rig.end(&follow).unwrap();
}

/// Each run noted: script, files as marked, folders.
fn noted(rig: &Rig) -> Vec<String> {
    let mut lines = Vec::new();
    for run in rig.store.noted().unwrap().installed {
        lines.push(run.script);
        lines.extend(
            run.placed.files().map(|file| format!("{}{}", if file.is_replaced { '*' } else { '+' }, file.path)),
        );
        lines.extend(run.placed.folders().map(|folder| format!("{folder}/")));
    }
    lines
}

fn removal(rig: &Rig) -> Removal {
    removal_of(rig, &Origin::Table, "Sample")
}

pub(super) fn removal_of(rig: &Rig, origin: &Origin, app: &str) -> Removal {
    Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &rig.store.noted().unwrap(), origin, app).unwrap()
}

/// Places `text` at `path` as the app `app` of `origin`.
pub(in crate::store) fn place(rig: &Rig, origin: &Origin, app: &str, path: &str, text: &str) {
    place_release(rig, origin, (app, "v1.0"), path, text);
}

/// The same, as a release of the app.
pub(in crate::store) fn place_release(
    rig: &Rig,
    origin: &Origin,
    (app, version): (&str, &str),
    path: &str,
    text: &str,
) {
    rig.serve("/x", text.as_bytes());
    let line: [Line<'_>; 1] = [("downloadFile", &["file", "https://example.com/x", "output", path])];
    let run = Order { origin: origin.clone(), version: version.into(), ..order(app, "a", &line) };
    let follow = rig.start(run);
    wait("the end", || follow.is_ended() || matches!(follow.look().phase, Phase::Asking(_)));
    if !follow.is_ended() {
        answer(&follow, true);
    }
    rig.end(&follow).unwrap();
}

pub(super) fn apps(rig: &Rig) -> Vec<(Origin, String)> {
    rig.store.noted().unwrap().installed.into_iter().map(|run| (run.origin, run.app)).collect()
}

fn names(files: &[removal::Leaving]) -> Vec<&str> {
    files.iter().map(|file| file.path.as_str()).collect()
}

#[test]
fn a_removal_takes_what_was_placed_and_nothing_else() {
    let rig = rig("remove");
    rig.put("3ds/Sample/own.sav", "save");
    rig.put("3ds/other.3dsx", "other");
    rig.put("3ds/Sample/covered", "before");
    let members: [(&str, &[u8]); 4] =
        [("3ds/Sample/a.3dsx", b"1"), ("3ds/Sample/covered", b"2"), ("3ds/Sample/data/x/y", b"3"), ("full/a", b"4")];
    install(&rig, "a.zip", &members);
    rig.put("full/own", "mine");
    let removal = removal(&rig);
    let files = ["/3ds/Sample/a.3dsx", "/3ds/Sample/covered", "/3ds/Sample/data/x/y", "/full/a"];
    assert_eq!(names(&removal.files), files);
    assert_eq!(removal.files.iter().filter(|file| file.is_replaced).count(), 1);
    // Another file keeps its folder.
    assert_eq!(removal.folders, ["/3ds/Sample/data", "/3ds/Sample/data/x"]);
    assert_eq!((removal.app.as_str(), removal.titles.len(), removal.left.len()), ("Sample", 0, 0));
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert_eq!(rig.card(), ["3ds/Sample/own.sav=save", "3ds/other.3dsx=other", "full/own=mine"]);
    let undone = rig.undone().concat();
    assert!(files.iter().all(|file| undone.contains(&(*file).into())), "{undone:?}");
    assert!(noted(&rig).is_empty());
    // A second removal finds nothing.
    assert!(self::removal(&rig).is_empty());
}

#[test]
fn a_file_that_undo_brought_back_is_the_persons() {
    let rig = rig("undone-install");
    rig.put("s/plugin", "mine");
    install(&rig, "a.zip", &[("s/plugin", b"new"), ("s/other", b"new")]);
    assert_eq!(names(&removal(&rig).files), ["/s/other", "/s/plugin"]);
    let entry = undo::entries(rig.fs.as_ref(), &rig.state).unwrap()[0].id;
    undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
    assert_eq!(rig.card(), ["s/other=new", "s/plugin=mine"]);
    let removal = removal(&rig);
    assert_eq!(names(&removal.files), ["/s/other"]);
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert_eq!(rig.card(), ["s/plugin=mine"]);
    assert!(noted(&rig).is_empty());
}

#[test]
fn an_update_taken_back_leaves_the_app_its_file() {
    let rig = rig("undone-update");
    let update =
        |version: &str, text: &str| install_release(&rig, "a.zip", version, &[("s/app.3dsx", text.as_bytes())]);
    let undo_last = || {
        let entry = undo::entries(rig.fs.as_ref(), &rig.state).unwrap().last().unwrap().id;
        undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
    };
    update("v1.0", "one");
    let (own, before) = (vec!["/s/app.3dsx"], noted(&rig));
    // The last one is installed twice.
    for (version, newer, is_older) in [("v1.1", "newer", true), ("v1.2", "newest", true), ("v1.2", "newest", true)] {
        update(version, newer);
        undo_last();
        let told = removal(&rig);
        assert_eq!(
            (rig.card(), names(&told.files), told.changed),
            (vec!["s/app.3dsx=one".into()], own.clone(), vec![])
        );
        let runs = rig.store.noted().unwrap().installed;
        let is_back = runs[0].placed.proof(rig.fs.as_ref()).map(|(_, is_back)| is_back);
        assert_eq!((noted(&rig), is_back), (before.clone(), Some(is_older)));
    }
    // Its removal may be taken back as well.
    rig.store.remove(&removal(&rig), Reach::Anywhere, false).unwrap();
    assert_eq!((rig.card().len(), noted(&rig).len()), (0, 0));
    undo_last();
    assert_eq!((noted(&rig), names(&removal(&rig).files)), (before, own));
    rig.put("s/app.3dsx", "mine");
    assert_eq!(removal(&rig).changed, ["/s/app.3dsx"]);
}

#[test]
fn a_second_install_of_a_release_taken_back_leaves_its_file() {
    let rig = rig("undone-again");
    let update =
        |version: &str, text: &str| install_release(&rig, "a.zip", version, &[("s/app.3dsx", text.as_bytes())]);
    let undone = || {
        rig.undo_last();
        let runs = rig.store.noted().unwrap().installed;
        (rig.card(), runs[0].placed.proof(rig.fs.as_ref()).map(|(_, is_back)| is_back))
    };
    update("v1.0", "one");
    for (version, text, stands, is_back) in [
        ("v1.0", "again", "one", false),
        ("v1.0", "once more", "one", false),
        ("v1.1", "newer", "one", true),
        // That one is of the release before.
        ("v1.1", "newest", "one", true),
    ] {
        update(version, text);
        assert_eq!(undone(), (vec![format!("s/app.3dsx={stands}")], Some(is_back)), "{text}");
    }
    update("v1.1", "newest");
    update("v1.1", "the last");
    assert_eq!(undone(), (vec!["s/app.3dsx=newest".into()], Some(false)));
}

#[test]
fn an_undone_removal_gives_the_app_back() {
    let rig = rig("undone-removal");
    let remove = || {
        rig.store.remove(&removal(&rig), Reach::Anywhere, false).unwrap();
        assert_eq!((rig.card().len(), noted(&rig).len()), (0, 0));
        undo::entries(rig.fs.as_ref(), &rig.state).unwrap().last().unwrap().id
    };
    install(&rig, "a.zip", &[("s/app.3dsx", b"new"), ("s/deep/data", b"new")]);
    let (before, entry) = (noted(&rig), remove());
    // Nothing tells of it while its files are gone.
    rig.put("s/app.3dsx", "mine");
    assert_eq!(noted(&rig).len(), 0, "another file at its place");
    std::fs::remove_file(rig.root.join("s/app.3dsx")).unwrap();
    undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
    assert_eq!((rig.card().len(), noted(&rig)), (2, before));
    assert_eq!(names(&removal(&rig).files), ["/s/app.3dsx", "/s/deep/data"]);
    // Once back, it stays while any file of it does.
    std::fs::remove_file(rig.root.join("s/app.3dsx")).unwrap();
    assert_eq!((noted(&rig).len(), names(&removal(&rig).files)), (5, vec!["/s/deep/data"]));
    install(&rig, "a.zip", &[("s/app.3dsx", b"new"), ("s/deep/data", b"new")]);
    // It goes again, folders included, and may be installed anew.
    remove();
    install(&rig, "a.zip", &[("s/app.3dsx", b"newer")]);
    assert_eq!(noted(&rig), ["a.zip", "+/s/app.3dsx", "/s/"]);
}

#[test]
fn any_file_that_undo_brought_back_tells_of_its_app() {
    let rig = rig("undone-partly");
    let is_told = |first: &str, before: &dyn Fn(), since: &dyn Fn()| {
        install(&rig, "a.zip", &[(first, b"new"), ("s/data", b"new")]);
        before();
        rig.store.remove(&removal(&rig), Reach::Anywhere, false).unwrap();
        since();
        assert_eq!((rig.card().len(), noted(&rig).len()), (0, 0));
        let entry = undo::entries(rig.fs.as_ref(), &rig.state).unwrap().last().unwrap().id;
        undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
        let told = removal(&rig);
        rig.store.remove(&told, Reach::Anywhere, false).unwrap();
        names(&told.files).contains(&"/s/data")
    };
    let (app, nothing) = ("s/app.3dsx", || ());
    assert!(is_told(app, &|| std::fs::remove_file(rig.root.join(app)).unwrap(), &nothing), "one was gone before");
    assert!(is_told("s/.DS_Store", &nothing, &nothing), "undo keeps no metadata of a Mac");
    let missing: [Line<'_>; 1] = [("downloadFile", &["file", "https://example.com/none", "output", "/s/none"])];
    let fails = || drop(rig.end(&rig.start(order("Sample", "a.zip", &missing))).unwrap_err());
    assert!(is_told(app, &nothing, &fails), "an install failed since");
}

#[test]
fn an_undone_removal_keeps_its_claim_to_a_shared_file() {
    let rig = rig("undone-shared");
    // The shared file sorts first.
    let shared = "/3ds/common.bin";
    let place = |app: &str, own: &'static str, text: &'static [u8]| {
        rig.serve("/shared", text);
        rig.serve("/own", app.as_bytes());
        let get = |link: &'static str, to: &'static str| ("downloadFile", [["file", link], ["output", to]].concat());
        let steps = [get("https://example.com/shared", shared), get("https://example.com/own", own)];
        let steps: Vec<Line<'_>> = steps.iter().map(|(kind, fields)| (*kind, &fields[..])).collect();
        rig.end(&rig.start(order(app, "a", &steps))).unwrap();
    };
    let told = |app: &str| removal_of(&rig, &Origin::Table, app);
    place("One", "/3ds/one.3dsx", b"common");
    place("Two", "/3ds/two.3dsx", b"common");
    rig.store.remove(&told("One"), Reach::Anywhere, false).unwrap();
    assert!(!rig.store.noted().unwrap().all().any(|run| run.app == "One"), "the shared file alone tells nothing");
    let entry = undo::entries(rig.fs.as_ref(), &rig.state).unwrap().last().unwrap().id;
    // The other's update is followed meanwhile.
    place("Two", "/3ds/two.3dsx", b"newer common");
    undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
    for (app, other, own) in [("One", "Two", "/3ds/one.3dsx"), ("Two", "One", "/3ds/two.3dsx")] {
        let told = told(app);
        assert_eq!((names(&told.files), told.shared), (vec![own], vec![(other.into(), shared.into())]));
    }
}

#[test]
fn a_changed_file_is_named_and_stays() {
    let rig = rig("changed-stays");
    install(&rig, "a.zip", &[("s/app.3dsx", b"new"), ("s/app.ini", b"new")]);
    rig.put("s/app.ini", "mine");
    let told = removal(&rig);
    assert_eq!((names(&told.files), &told.changed[..]), (vec!["/s/app.3dsx"], &["/s/app.ini".to_string()][..]));
    rig.store.remove(&told, Reach::Anywhere, false).unwrap();
    assert_eq!((rig.card(), noted(&rig).len()), (vec!["s/app.ini=mine".to_string()], 0));
}

#[test]
fn an_update_that_failed_while_landing_leaves_the_app_its_files() {
    let is_armed = Arc::new(AtomicBool::new(false));
    let armed = is_armed.clone();
    let fails = move |op: Op<'_>| matches!(op, Op::Rename(_, "/s/b")) && armed.swap(false, Ordering::Relaxed);
    let rig = rig_at("landing-failed", Box::new(move |op| fails(op).then_some(Act::Fail)));
    install(&rig, "a.zip", &[("s/a", b"old"), ("s/b", b"old")]);
    rig.serve("/a.zip", &zip(&[("s/a", b"newer"), ("s/b", b"newer")]));
    is_armed.store(true, Ordering::Relaxed);
    rig.end(&rig.start(order("Sample", "a.zip", &[ARCHIVE, UNPACK, DELETE_ARCHIVE]))).unwrap_err();
    assert_eq!(rig.card(), ["s/a=newer", "s/b=old"]);
    let told = removal(&rig);
    assert_eq!((names(&told.files), told.changed), (vec!["/s/a", "/s/b"], vec![]));
}

#[test]
fn a_time_told_to_the_second_is_the_one_the_card_keeps() {
    let rig = rig("fat-times");
    install(&rig, "a.zip", &[("s/app.3dsx", b"new")]);
    let at = "/s/app.3dsx";
    rig.put(&at[1..], "new");
    let kept = look(rig.fs.as_ref(), at).mtime.unwrap();
    // FAT drops the odd second once the file is closed.
    for (written, is_own) in [(kept, true), (kept + 1, true), (kept + 2, false), (kept - 1, false)] {
        let note = std::fs::read_to_string(rig.root.join(&STORE_FILE[1..])).unwrap();
        let line = note.lines().find(|line| line.contains(at)).unwrap();
        rig.put(&STORE_FILE[1..], &note.replace(line, &format!("+\t{at}\t3/{written}")));
        assert_eq!(names(&removal(&rig).files) == [at], is_own, "noted at {written}, kept as {kept}");
    }
}

#[test]
fn a_removal_past_undo_loses_nothing_unless_told() {
    let rig = rig("remove-large");
    size_undo(&rig, 64);
    install(&rig, "a.zip", &[("saves/x.bin", b"tiny"), ("saves/y.bin", b"y")]);
    assert!(removal(&rig).is_kept(&rig.state));
    // As if the app had brought it this large.
    let line = rig.line("/saves/x.bin");
    rig.put_sized("saves/x.bin", 65 << 20);
    let note = std::fs::read_to_string(rig.root.join(&STORE_FILE[1..])).unwrap();
    rig.put(&STORE_FILE[1..], &note.replace(&line, &rig.line("/saves/x.bin")));
    let removal = removal(&rig);
    assert_eq!((removal.files[0].size, removal.is_kept(&rig.state)), (65 << 20, false));
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert_eq!((rig.card().len(), rig.undone().len()), (2, 0));
    rig.store.remove(&removal, Reach::Anywhere, true).unwrap();
    assert_eq!((rig.card().len(), rig.undone().len()), (0, 0));
}

#[test]
fn start_up_files_stay_and_are_named() {
    let rig = rig("remove-start");
    let members: [(&str, &[u8]); 3] = [("boot.3dsx", b"1"), ("a.txt", b"2"), ("b.txt", b"3")];
    rig.serve("/a.zip", &zip(&members));
    let follow = rig.start(order("Sample", "a.zip", &[ARCHIVE, UNPACK, DELETE_ARCHIVE]));
    assert_eq!(answer(&follow, true), Ask::Guarded(listed(&["/boot.3dsx"])));
    rig.end(&follow).unwrap();
    let removal = removal(&rig);
    assert_eq!((names(&removal.files), removal.left.clone()), (vec!["/a.txt", "/b.txt"], vec!["/boot.3dsx".into()]));
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert_eq!(rig.card(), ["boot.3dsx=1"]);
    let listed =
        ["%FIRM%/a.firm", "/boot.firm", "%3DSX%/none.3dsx", "%3DSX%/a.3dsx", "/3ds/kgb/settings.ini", "a", "/d"];
    for file in ["luma/payloads/a.firm", "boot.firm", "3ds/a.3dsx", "d/in"] {
        rig.put(file, "x");
    }
    rig.put("3ds/kgb/settings.ini", "");
    let removal =
        Removal::listed(rig.fs.as_ref(), rig.system.as_ref(), &Noted::default(), "Sample", &listed, &[TITLE]).unwrap();
    assert_eq!(names(&removal.files), ["/3ds/a.3dsx"]);
    assert_eq!((removal.left.len(), removal.titles.len(), removal.folders.len()), (2, 0, 0));
}

#[test]
fn a_title_is_named_and_left_to_its_own_uninstall() {
    let rig = rig("remove-title");
    rig.serve("/a.cia", &test_cia(TITLE));
    rig.end(&rig.start(order("Sample", "a.cia", &PACKAGE))).unwrap();
    let removal = removal(&rig);
    assert_eq!((removal.titles.clone(), removal.is_empty()), (vec![TITLE], false));
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert_eq!((rig.titles(), noted(&rig)), (vec![TITLE], vec!["a.cia".into()]));
    let listed = Removal::listed(
        rig.fs.as_ref(),
        rig.system.as_ref(),
        &Noted::default(),
        "Sample",
        &[],
        &[TITLE, TITLE + 0x100],
    )
    .unwrap();
    assert_eq!(listed.titles, [TITLE]);
}

#[test]
fn a_second_install_replaces_the_first_and_its_note() {
    let rig = rig("again");
    rig.put("3ds/Sample/covered", "before");
    let first: [(&str, &[u8]); 4] =
        [("3ds/Sample/a", b"1"), ("3ds/Sample/covered", b"1"), ("3ds/Sample/d/old", b"1"), ("3ds/Sample/gone", b"1")];
    install(&rig, "a.zip", &first);
    std::fs::remove_file(rig.root.join("3ds/Sample/gone")).unwrap();
    install(&rig, "a.zip", &[("3ds/Sample/a", b"2"), ("3ds/Sample/covered", b"2"), ("3ds/Sample/new", b"2")]);
    // The app's own files stay new; leftovers stay noted.
    let wanted =
        ["a.zip", "+/3ds/Sample/a", "*/3ds/Sample/covered", "+/3ds/Sample/d/old", "+/3ds/Sample/new", "/3ds/Sample/d/"];
    assert_eq!(noted(&rig), wanted);
    assert_eq!(rig.card()[0], "3ds/Sample/a=2");
    assert!(rig.undone().concat().contains(&"/3ds/Sample/a".into()), "the first version can come back");
}

#[test]
fn another_script_of_the_app_takes_over_what_it_places() {
    let rig = rig("two-scripts");
    install(&rig, "old.zip", &[("s/plugin", b"old"), ("s/only", b"old")]);
    install(&rig, "new.zip", &[("s/plugin", b"new")]);
    assert_eq!(noted(&rig), ["new.zip", "+/s/plugin", "old.zip", "+/s/only", "/s/"]);
    install(&rig, "old.zip", &[("s/plugin", b"old"), ("s/only", b"old")]);
    assert_eq!(noted(&rig), ["old.zip", "+/s/only", "+/s/plugin", "/s/"]);
    assert_eq!(names(&removal(&rig).files), ["/s/only", "/s/plugin"]);
}

#[test]
fn a_script_that_removes_an_app_clears_its_note() {
    let rig = rig("remove-script");
    install(&rig, "a.zip", &[("s/plugin", b"1")]);
    let steps: [Line<'_>; 1] = [("deleteFile", &["file", "/s/plugin"])];
    rig.end(&rig.start(order("Sample", "Remove", &steps))).unwrap();
    assert!(noted(&rig).is_empty() && rig.card() == ["s/"]);
}

#[test]
fn a_changed_note_never_leads_a_removal_astray() {
    let rig = rig("note-changed");
    rig.put("keep.txt", "x");
    std::fs::create_dir_all(rig.root.join("Nintendo 3DS")).unwrap();
    rig.put("Nintendo 3DS/a", "x");
    let fs = rig.fs.as_ref();
    crate::card::ensure_dirs(fs, dirs::APP).unwrap();
    crate::card::write_whole(fs, "/3ds/kgb/settings.ini", b"x").unwrap();
    let files =
        ["/3ds/kgb/settings.ini", "/Nintendo 3DS/a", "/x/../keep.txt", "keep.txt", "/3ds"].map(|path| rig.line(path));
    let text = format!("run\t\tSample\ta\tv1\t2026-01-01\t5\n{}/\t/3ds\n/\t/3ds/kgb\n/\t/\n=\tFFFF\n", files.concat());
    crate::card::write_whole(fs, STORE_FILE, text.as_bytes()).unwrap();
    let removal = removal(&rig);
    assert!(removal.is_empty() && removal.folders.is_empty(), "{removal:?}");
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert!(rig.root.join("Nintendo 3DS/a").exists() && rig.root.join("3ds/kgb/settings.ini").exists());
}

#[test]
fn a_start_clears_what_a_cut_run_left_aside() {
    let rig = rig("cut-run");
    // Its own start has cleared the folder once this ran.
    rig.run(&[("mkdir", &["directory", "/a"])]).unwrap();
    rig.put("3ds/kgb/queue/0-1-members/0/1", "half");
    rig.put("3ds/kgb/queue/0-2-a.zip", "half");
    let _next = Installer::start(rig.system.clone(), rig.fs.clone(), rig.state.clone()).unwrap();
    wait("a clean folder", || rig.aside().is_empty());
}
