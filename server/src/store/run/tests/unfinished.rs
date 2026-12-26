//! What is noted of a run that ended badly.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::host::HostFs;
use crate::state::Reach;
use crate::store::note::Noted;
use crate::store::tests::{Line, size_undo};

/// A step that fails: no such file.
const FAILS: (&str, &[&str]) = ("deleteFile", &["file", "/none"]);
const UNPACK: (&str, &[&str]) = ("extractFile", &["file", "/a.zip", "input", "", "output", "/"]);

#[test]
fn a_failed_run_tells_what_its_finished_steps_placed() {
    let rig = rig("unfinished");
    rig.put("s/old", "old");
    rig.serve("/Sample.cia", &test_cia(TITLE));
    rig.serve("/a.zip", &zip(&[("s/old", b"new"), ("s/one", b"1")]));
    let package = ("downloadFile", &["file", "https://example.com/Sample.cia", "output", "/Sample.cia"][..]);
    let install = ("installCia", &["file", "/Sample.cia"][..]);
    let drop_package = ("deleteFile", &["file", "/Sample.cia"][..]);
    let steps = [ARCHIVE, UNPACK, DELETE_ARCHIVE, package, install, drop_package, FAILS];
    assert_eq!(rig.failure(&steps), Failure::NotFound);
    let noted = rig.store.noted().unwrap();
    let [run] = &noted.unfinished[..] else { panic!("{noted:?}") };
    assert_eq!((noted.installed.len(), run.script.as_str(), run.is_unfinished), (0, "Sample.zip", true));
    let removal = removal(&rig);
    assert_eq!((leaving(&removal), &removal.titles[..]), (vec![("/s/old", true), ("/s/one", false)], &[TITLE][..]));
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    // The title is still there, so the note is too.
    let left = rig.store.noted().unwrap().unfinished;
    assert_eq!((rig.card(), left[0].placed.titles().collect()), (vec!["s/".into()], vec![TITLE]));
}

#[test]
fn a_run_that_changed_nothing_is_not_noted() {
    let rig = rig("unfinished-none");
    rig.put("old", "old");
    assert_eq!(rig.failure(&[FAILS]), Failure::NotFound);
    assert_eq!(rig.failure(&[("deleteFile", &["file", "/old"]), FAILS]), Failure::NotFound);
    assert!(rig.fs.stat(STORE_FILE).is_err(), "no file for nothing");
    // Nor is one that ended well with only a folder.
    rig.run(&[("mkdir", &["directory", "/made"])]).unwrap();
    assert_eq!(rig.store.noted().unwrap(), Noted::default());
}

#[test]
fn a_failed_update_leaves_the_installed_version() {
    let rig = rig("unfinished-update");
    rig.serve("/a.zip", &zip(&[("s/one", b"1")]));
    rig.run(&[ARCHIVE, UNPACK, DELETE_ARCHIVE]).unwrap();
    rig.serve("/a.zip", &zip(&[("s/one", b"2"), ("s/two", b"2")]));
    let next = |steps: &[Line<'_>]| {
        rig.end(&rig.start(Order { version: "v2.0".into(), ..order("Sample", "Sample.zip", steps) }))
    };
    for _ in 0..2 {
        next(&[ARCHIVE, UNPACK, DELETE_ARCHIVE, FAILS]).unwrap_err();
        let noted = rig.store.noted().unwrap();
        let versions = |runs: &[Installed]| runs.iter().map(|run| run.version.clone()).collect::<Vec<_>>();
        assert_eq!(
            (versions(&noted.installed), versions(&noted.unfinished)),
            (vec!["v1.0".into()], vec!["v2.0".into()])
        );
        assert_eq!(leaving(&removal(&rig)), [("/s/one", false), ("/s/two", false)]);
    }
    // One that ends well takes over what both left.
    rig.serve("/a.zip", &zip(&[("s/one", b"3")]));
    next(&[ARCHIVE, UNPACK, DELETE_ARCHIVE]).unwrap();
    let noted = rig.store.noted().unwrap();
    assert_eq!((noted.installed.len(), noted.installed[0].version.as_str(), noted.unfinished.len()), (1, "v2.0", 0));
    assert_eq!(leaving(&removal(&rig)), [("/s/one", false), ("/s/two", false)]);
}

#[test]
fn folders_made_before_a_landing_failed_are_noted() {
    let rig = rig_at("unfinished-folders", once(Act::Fail, |op| matches!(op, Op::Rename(_, "/s/b/one"))));
    rig.serve("/a.zip", &zip(&[("s/b/one", b"1")]));
    assert_eq!(rig.failure(&[ARCHIVE, UNPACK, DELETE_ARCHIVE]), Failure::AccessDenied);
    let removal = removal(&rig);
    assert_eq!((removal.files.len(), &removal.folders[..]), (0, &["/s".to_string(), "/s/b".into()][..]));
    assert!(!removal.is_empty());
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert_eq!((rig.card(), rig.store.noted().unwrap()), (Vec::<String>::new(), Noted::default()));
}

#[test]
fn a_failed_run_tells_what_it_moved_and_where_from() {
    let rig = rig("unfinished-moved");
    rig.put("roms/a.sfc", "my game");
    assert_eq!(rig.failure(&[("move", &["old", "/roms", "new", "/other"]), FAILS]), Failure::NotFound);
    let told = removal(&rig);
    assert_eq!((told.is_empty(), &told.moved[..]), (true, &[moved("/roms", "/other")][..]));
}

#[test]
fn the_next_try_replaces_an_unfinished_runs_files_unasked() {
    let rig = rig("unfinished-again");
    size_undo(&rig, 0);
    rig.serve("/a.3dsx", b"program");
    assert_eq!(rig.failure(&[DOWNLOAD, FAILS]), Failure::NotFound);
    rig.run(&[DOWNLOAD]).unwrap();
}

#[test]
fn what_an_unfinished_run_holds_no_other_app_removes() {
    let rig = rig("unfinished-held");
    rig.serve("/a.3dsx", b"program");
    rig.run(&[DOWNLOAD]).unwrap();
    let failed = rig.end(&rig.start(order("Other", "other", &[DOWNLOAD, FAILS])));
    assert_eq!(failed.unwrap_err().failure, Failure::NotFound);
    assert!(removal(&rig).files.is_empty());
    // Nor does the signed table's row.
    let (noted, row) = (rig.store.noted().unwrap(), ["/3ds/Sample/a.3dsx"]);
    let told = Removal::listed(rig.fs.as_ref(), rig.system.as_ref(), &noted, "Sample", &row, &[]).unwrap();
    assert_eq!(told.files, []);
}

#[test]
fn each_change_is_noted_before_the_next_step() {
    let package = ("downloadFile", &["file", "https://example.com/Sample.cia", "output", "/Sample.cia"][..]);
    let install = ("installCia", &["file", "/Sample.cia"][..]);
    let title = format!("{TITLE:016X}");
    let cases: [(&str, &[Line<'_>], &str); 2] = [
        ("noted-files", &[ARCHIVE, UNPACK, DELETE_ARCHIVE, FAILS], "/s/old"),
        ("noted-title", &[package, install, FAILS], &title),
    ];
    for (test, steps, told) in cases {
        let note = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit").join(test);
        let (note, seen) = (note.join(&STORE_FILE[1..]), Arc::new(Mutex::new(String::new())));
        let last = seen.clone();
        // The note as it is when the last step begins.
        let at = move |op: Op<'_>| {
            if matches!(op, Op::Stat("/none")) {
                *last.lock().unwrap() = std::fs::read_to_string(&note).unwrap_or_default();
            }
            None
        };
        let rig = rig_at(test, Box::new(at));
        rig.put("s/old", "old");
        rig.serve("/Sample.cia", &test_cia(TITLE));
        rig.serve("/a.zip", &zip(&[("s/old", b"new")]));
        assert_eq!(rig.failure(steps), Failure::NotFound);
        assert!(seen.lock().unwrap().contains(told), "{test}: {seen:?}");
    }
}

/// Copies `from` whole to `to`.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else if std::fs::copy(entry.path(), &to).is_ok() {
            let time = entry.metadata().unwrap().modified().unwrap();
            std::fs::File::options().write(true).open(to).unwrap().set_modified(time).unwrap();
        }
    }
}

/// Every file and folder below `root` but `/3ds`.
fn standing(root: &Path, folder: &str, found: &mut BTreeMap<String, Option<String>>) {
    for entry in std::fs::read_dir(root.join(folder)).unwrap() {
        let entry = entry.unwrap();
        let path = format!("{folder}{}", entry.file_name().to_string_lossy());
        if entry.file_type().unwrap().is_dir() {
            if path != "3ds" {
                standing(root, &format!("{path}/"), found);
                found.insert(format!("/{path}"), None);
            }
        } else {
            found.insert(format!("/{path}"), std::fs::read_to_string(entry.path()).ok());
        }
    }
}

#[test]
fn a_power_cut_right_after_a_move_leaves_the_file_to_the_person() {
    let path = "/3ds/Sample/a.3dsx";
    let delete = ("deleteFile", &["file", path][..]);
    let steps = [delete, ("move", &["old", "/roms/a", "new", path])];
    let store = || Origin::Added("https://example.org/store".into());
    let apps = [(Origin::Table, "Sample"), (Origin::Table, "Other"), (store(), "Sample")];
    // Noted before by this script, another, another app, another store.
    let noted = [(0, "Sample.zip"), (0, "other"), (1, "other"), (2, "Sample.zip")].map(Some);
    // Without one, the run covers its own file.
    for earlier in noted.into_iter().chain([None]) {
        let cut = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit/moved-cut");
        std::fs::remove_dir_all(&cut).ok();
        let (root, to) = (cut.with_file_name("moved-cut-card"), cut.clone());
        // The card between the move and the note of it.
        let at = move |_: Op<'_>| {
            let has_moved = std::fs::read(root.join(&path[1..])).is_ok_and(|text| text == b"mine");
            if has_moved && !to.exists() {
                copy(&root, &to);
            }
            None
        };
        let rig = rig_at("moved-cut-card", Box::new(at));
        rig.put("roms/a", "mine");
        rig.serve("/a.3dsx", b"program");
        if let Some((app, script)) = earlier {
            let (origin, name) = apps[app].clone();
            rig.end(&rig.start(Order { origin, ..order(name, script, &[DOWNLOAD]) })).unwrap();
            rig.run(&steps).unwrap();
        } else {
            rig.run(&[DOWNLOAD, steps[1]]).unwrap();
        }
        let note = std::fs::read_to_string(cut.join(&STORE_FILE[1..])).unwrap();
        // The next run begins in another second.
        let (head, rest) = note.split_once('\n').unwrap();
        let note = format!("{}\t1\n{rest}", head.rsplit_once('\t').unwrap().0);
        std::fs::write(cut.join(&STORE_FILE[1..]), &note).unwrap();
        assert!(earlier.is_none() || note.contains(&format!("+\t{path}\t")), "{note}");
        let restore = || {
            std::fs::remove_dir_all(&rig.root).unwrap();
            copy(&cut, &rig.root);
        };
        let remove_all = || {
            for (origin, app) in &apps {
                let noted = rig.store.noted().unwrap();
                let told = Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &noted, origin, app).unwrap();
                assert!(leaving(&told).iter().all(|(gone, _)| *gone != path), "{earlier:?}: {told:?}: {note}");
                rig.store.remove(&told, Reach::Anywhere, false).unwrap();
            }
            assert!(rig.card().contains(&format!("{}=mine", &path[1..])), "{earlier:?}: {:?}", rig.card());
        };
        restore();
        remove_all();
        // Nor once another run is noted and `/roms/a` is back.
        for (app, script) in [("Third", "third"), ("Sample", "Sample.zip")] {
            restore();
            rig.put("roms/a", "again");
            let beside = ("downloadFile", &["file", "https://example.com/a.3dsx", "output", "/b"][..]);
            rig.end(&rig.start(order(app, script, &[beside]))).unwrap();
            remove_all();
        }
        // An app that puts its own there may remove it.
        restore();
        // Told from the first one by its size.
        rig.serve("/a.3dsx", b"another program");
        rig.end(&rig.start(order("Third", "third", &[DOWNLOAD]))).unwrap();
        let noted = rig.store.noted().unwrap();
        let told = Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &noted, &Origin::Table, "Third").unwrap();
        assert_eq!(leaving(&told), [(path, true)], "{earlier:?}");
        // An update asks before it goes for good.
        restore();
        size_undo(&rig, 0);
        let follow = rig.start(order("Sample", "Sample.zip", &[delete]));
        assert_eq!(answer(&follow, false), Ask::Lost(listed(&[path])), "{earlier:?}");
        rig.end(&follow).unwrap_err();
    }
}

/// The card at each moment of a run of `steps`.
struct Cuts {
    rig: Rig,
    folder: PathBuf,
    moments: std::ops::Range<usize>,
}

impl Cuts {
    fn new(test: &str, prepare: impl Fn(&Rig), steps: &[Line<'_>]) -> Cuts {
        let folder =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit").join(format!("{test}-cuts"));
        std::fs::remove_dir_all(&folder).ok();
        let (root, count) = (folder.with_file_name(test), Arc::new(AtomicUsize::new(0)));
        let at = {
            let (folder, count) = (folder.clone(), count.clone());
            // The card as it is before each operation.
            move |_: Op<'_>| {
                copy(&root, &folder.join(count.fetch_add(1, Ordering::Relaxed).to_string()));
                None
            }
        };
        let rig = rig_at(test, Box::new(at));
        prepare(&rig);
        let first = count.load(Ordering::Relaxed);
        assert_eq!(rig.failure(steps), Failure::NotFound);
        let last = count.load(Ordering::Relaxed);
        assert!(last - first > 50, "{first} to {last}");
        Cuts { rig, folder, moments: first..last }
    }

    /// Each moment's number, card, and note as read.
    fn each(&self) -> impl Iterator<Item = (usize, HostFs, Noted)> {
        self.moments.clone().map(|cut| {
            let fs = HostFs::new(self.folder.join(cut.to_string())).unwrap();
            let noted = Notes::default().read(&fs, &self.rig.state).unwrap();
            (cut, fs, noted)
        })
    }

    fn told(&self, fs: &HostFs, noted: &Noted, origin: &Origin, app: &str) -> Removal {
        Removal::noted(fs, self.rig.system.as_ref(), noted, origin, app).unwrap()
    }
}

#[test]
fn a_power_cut_at_any_moment_leaves_a_true_note() {
    let files = [("roms/a.sfc", "my game"), ("s/old", "old"), ("s/keep", "keep"), ("b", "covered")];
    let prepare = |rig: &Rig| {
        files.iter().for_each(|(path, text)| rig.put(path, text));
        rig.serve("/a.zip", &zip(&[("s/old", b"new"), ("s/one", b"1"), ("s/deep/er/two", b"2"), ("a", b"a")]));
    };
    let steps = [
        ARCHIVE,
        UNPACK,
        DELETE_ARCHIVE,
        ("mkdir", &["directory", "/made/here"][..]),
        ("move", &["old", "/roms/a.sfc", "new", "/made/a.sfc"]),
        ("move", &["old", "/s/one", "new", "/s/moved"]),
        ("move", &["old", "/a", "new", "/b"]),
        FAILS,
    ];
    let cuts = Cuts::new("power", prepare, &steps);
    let before: BTreeMap<String, String> =
        files.iter().map(|(path, text)| (format!("/{path}"), (*text).to_string())).collect();
    for (cut, fs, noted) in cuts.each() {
        assert!(noted.installed.is_empty());
        let told = cuts.told(&fs, &noted, &Origin::Table, "Sample");
        let mut now = BTreeMap::new();
        standing(fs.root(), "", &mut now);
        let goes = |path: &str| told.files.iter().any(|file| file.path == path);
        let is_told = |path: &str| goes(path) || told.moved.iter().any(|moved| moved.to == path);
        for (path, text) in now.iter().filter(|(path, _)| *path != "/s" && *path != "/roms") {
            let was = before.get(path);
            // The person's own file is never the app's.
            assert!(was.is_none() || was != text.as_ref() || !goes(path), "{cut}: {path} in {told:?}");
            assert!(text.as_deref() != Some("my game") || !goes(path), "{cut}: {path} in {told:?}");
            // What was not there before is told.
            let is_noted = || noted.unfinished.iter().any(|run| run.placed.folders().any(|folder| folder == path));
            let is_known = if text.is_some() { is_told(path) } else { is_noted() };
            assert!(was.is_some() || is_known, "{cut}: {path} not in {told:?}");
        }
        // Files that come later to announced paths.
        let missing = ["/s/one", "/s/deep/er/two", "/a", "/s/moved"].map(|path| (path, now.contains_key(path)));
        for (path, _) in missing.iter().filter(|(_, is_there)| !is_there) {
            crate::card::ensure_dirs(&fs, paths::parent(path)).unwrap();
            crate::card::write_whole(&fs, path, b"later").unwrap();
        }
        let noted = Notes::default().read(&fs, &cuts.rig.state).unwrap();
        let told = cuts.told(&fs, &noted, &Origin::Table, "Sample");
        let is_missing = |path: &str| missing.contains(&(path, false));
        assert!(told.files.iter().all(|file| !is_missing(&file.path)), "{cut}: {missing:?} in {told:?}");
    }
}

#[test]
fn a_power_cut_in_an_update_leaves_each_file_its_app() {
    let store = Origin::Added("1".into());
    let place = |rig: &Rig, origin: &Origin, app: &str, members: &[(&str, &[u8])]| {
        rig.serve("/a.zip", &zip(members));
        let steps = [ARCHIVE, UNPACK, DELETE_ARCHIVE];
        rig.end(&rig.start(Order { origin: origin.clone(), ..order(app, "Sample.zip", &steps) })).unwrap();
    };
    let prepare = |rig: &Rig| {
        place(rig, &store, "Other", &[("s/theirs", b"theirs"), ("s/both", b"theirs")]);
        place(rig, &Origin::Table, "Fellow", &[("s/shared", b"fellow")]);
        place(rig, &Origin::Table, "Sample", &[("s/one", b"first"), ("s/two", b"first")]);
        let paths = ["s/one", "s/two", "s/both", "s/shared", "s/more"];
        rig.serve("/a.zip", &zip(&paths.map(|path| (path, &b"new"[..]))));
    };
    let cuts = Cuts::new("power-update", prepare, &[ARCHIVE, UNPACK, DELETE_ARCHIVE, FAILS]);
    for (cut, fs, noted) in cuts.each() {
        assert_eq!(noted.installed.len(), 3, "{cut}");
        let mut now = BTreeMap::new();
        standing(fs.root(), "", &mut now);
        let of = |origin: &Origin, app: &str| {
            let told = cuts.told(&fs, &noted, origin, app);
            let shared = told.shared.into_iter().map(|(_, path)| path);
            told.files.into_iter().map(|file| file.path).chain(shared).collect::<Vec<_>>()
        };
        let (own, other) = (of(&Origin::Table, "Sample"), of(&store, "Other"));
        // Whoever placed it last, while it is there.
        let shared: Vec<&str> = now.keys().map(String::as_str).filter(|path| *path == "/s/shared").collect();
        assert_eq!(of(&Origin::Table, "Fellow"), shared, "{cut}");
        for (path, text) in now.iter().filter(|(path, _)| path.starts_with("/s/")) {
            let is_theirs = text.as_deref() == Some("theirs");
            let is_own = !is_theirs && text.as_deref() != Some("fellow");
            assert_eq!((own.contains(path), other.contains(path)), (is_own, is_theirs), "{cut}: {path}: {text:?}");
        }
    }
}
