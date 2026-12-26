//! What one app's note says of another's.

use super::card::{apps, place, removal_of};
use super::*;
use crate::platform::{Media, Title};
use crate::storage::STORE_FILE;
use crate::store::note::Moved;

const NOTE_LIMIT: usize = 1 << 20;
/// How a file that is not there looked.
const NONE: Seen = Seen { size: 0, mtime: None };

fn added(store: &str) -> Origin {
    Origin::Added(store.into())
}

fn names(removal: &Removal) -> Vec<&str> {
    removal.files.iter().map(|file| file.path.as_str()).collect()
}

#[test]
fn a_file_of_two_apps_goes_with_the_last_one() {
    let rig = rig("covered-by-another");
    place(&rig, &Origin::Table, "One", "/luma/plugins/p.3gx", "one");
    place(&rig, &Origin::Table, "One", "/luma/plugins/q.3gx", "one");
    place(&rig, &Origin::Table, "Two", "/luma/plugins/P.3gx", "two");
    let of = |app: &str| removal_of(&rig, &Origin::Table, app);
    let shared = |app: &str, path: &str| [(app.to_string(), path.to_string())];
    let one = of("One");
    assert_eq!(
        (names(&one), &one.shared[..]),
        (vec!["/luma/plugins/q.3gx"], &shared("Two", "/luma/plugins/p.3gx")[..])
    );
    let two = of("Two");
    assert_eq!((names(&two), &two.shared[..]), (vec![], &shared("One", "/luma/plugins/P.3gx")[..]));
    // An update by either keeps it a file of both.
    place(&rig, &Origin::Table, "One", "/luma/plugins/p.3gx", "newer");
    assert_eq!((names(&of("Two")).len(), of("Two").shared.len()), (0, 1));
    rig.store.remove(&of("Two"), Reach::Anywhere, false).unwrap();
    assert_eq!((rig.card().len(), apps(&rig)), (2, vec![(Origin::Table, "One".into())]));
    rig.store.remove(&of("One"), Reach::Anywhere, false).unwrap();
    assert_eq!((rig.card().len(), apps(&rig)), (0, vec![]));
}

#[test]
fn a_folder_goes_with_the_last_app_that_has_a_file_in_it() {
    let rig = rig("folder-shared");
    for app in ["One", "Two"] {
        place(&rig, &Origin::Table, app, "/pack/deep/a.bin", app);
    }
    for app in ["One", "Two"] {
        rig.store.remove(&removal_of(&rig, &Origin::Table, app), Reach::Anywhere, false).unwrap();
    }
    assert_eq!(rig.card(), [""; 0]);
}

#[test]
fn a_store_never_speaks_for_another_stores_app() {
    let rig = rig("two-stores");
    let (table, first, second) = (Origin::Table, added("1"), added("2"));
    for (origin, path) in [(&table, "/3ds/good.3dsx"), (&first, "/3ds/first.3dsx"), (&second, "/3ds/second.3dsx")] {
        place(&rig, origin, "Sample", path, "x");
    }
    let all = [&second, &first, &table].map(|origin| (origin.clone(), "Sample".to_string()));
    assert_eq!(apps(&rig), all);
    let row = Removal::listed(
        rig.fs.as_ref(),
        rig.system.as_ref(),
        &rig.store.noted().unwrap(),
        "Sample",
        &["%3DSX%/good.3dsx", "%3DSX%/first.3dsx"],
        &[],
    );
    assert_eq!(names(&row.unwrap()), ["/3ds/good.3dsx"]);
    let removal = removal_of(&rig, &first, "Sample");
    assert_eq!((names(&removal), &removal.origin), (vec!["/3ds/first.3dsx"], &first));
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert_eq!(apps(&rig), [all[0].clone(), all[2].clone()]);
}

#[test]
fn a_file_belongs_to_the_store_whose_run_placed_it_last() {
    let rig = rig("placed-last");
    let (table, store, path) = (Origin::Table, added("1"), "/3ds/good.3dsx");
    place(&rig, &table, "Good", "/3ds/more.3dsx", "good");
    for (last, earlier) in [(&table, &store), (&store, &table), (&table, &store)] {
        place(&rig, last, "Good", path, "x");
        assert!(names(&removal_of(&rig, last, "Good")).contains(&path), "{last:?}");
        assert!(!names(&removal_of(&rig, earlier, "Good")).contains(&path), "{earlier:?}");
    }
    // The added store's app has nothing left to its name.
    assert_eq!(apps(&rig), [(table, "Good".to_string())]);
}

#[test]
fn what_an_added_store_replaced_is_no_longer_the_tables() {
    let rig = rig("standing");
    let (table, store) = (Origin::Table, added("1"));
    let paths = ["/3ds/a.3dsx", "/3ds/b.3dsx"];
    paths.iter().for_each(|path| place(&rig, &table, "Good", path, "good"));
    rig.serve("/a.cia", &test_cia(TITLE));
    let package = [
        ("downloadFile", &["file", "https://example.com/a.cia", "output", "/a.cia"][..]),
        ("installCia", &["file", "/a.cia"]),
        ("deleteFile", &["file", "/a.cia"]),
    ];
    rig.end(&rig.start(order("Good", "cia", &package))).unwrap();
    let elsewhere = |origin: &Origin| {
        let noted = rig.store.noted().unwrap();
        let mut others = noted.all().filter(|run| run.origin != *origin);
        let has_title = others.any(|run| run.placed.titles().contains(&TITLE));
        (paths.map(|path| noted.is_file_of_another(origin, path)), has_title)
    };
    assert_eq!((elsewhere(&table), elsewhere(&store)), (([false; 2], false), ([true; 2], true)));
    place(&rig, &store, "Nice", paths[1], "nice");
    let follow = rig.start(Order { origin: store.clone(), ..order("Nice", "cia", &package) });
    assert!(matches!(answer(&follow, true), Ask::Title(_)));
    rig.end(&follow).unwrap();
    assert_eq!((elsewhere(&table), elsewhere(&store)), (([false, true], true), ([true, false], false)));
}

#[test]
fn folders_go_with_the_app_that_took_the_last_file_in_them() {
    let rig = rig("folders-pass");
    let (outer, inner, path) = ("/3ds/good", "/3ds/good/data", "/3ds/good/data/a.bin");
    rig.serve("/x", b"good");
    let steps = [
        ("mkdir", &["directory", outer][..]),
        ("mkdir", &["directory", inner]),
        ("mkdir", &["directory", "/3ds/good/empty"]),
        ("downloadFile", &["file", "https://example.com/x", "output", path]),
    ];
    rig.end(&rig.start(order("Good", "a", &steps))).unwrap();
    for (origin, app) in [(added("1"), "Nice"), (Origin::Table, "Other")] {
        place(&rig, &origin, app, path, "other");
        // A folder without its files does not pass.
        assert_eq!(removal_of(&rig, &origin, app).folders, [inner], "{app}");
    }
    rig.store.remove(&removal_of(&rig, &Origin::Table, "Other"), Reach::Anywhere, true).unwrap();
    assert_eq!(rig.card(), ["3ds/good/empty/"]);
}

#[test]
fn a_file_an_app_lists_goes_with_it_whoever_counts_its_folder() {
    let rig = rig("listed-or-counted");
    let folder = format!("/3ds/{}", "d".repeat(200));
    let mut placed = Placed::default();
    placed.add_folder(&folder);
    (0..5200).for_each(|at| placed.add_file(&format!("{folder}/{at:04}"), false, NONE));
    let run = Installed {
        origin: added("1"),
        app: "Nice".into(),
        script: "a".into(),
        when: 1,
        placed,
        ..Installed::default()
    };
    rig.store.notes.add(rig.fs.as_ref(), &rig.state, run).unwrap();
    let path = format!("{folder}/good.3dsx");
    place(&rig, &Origin::Table, "Good", &path, "good");
    assert_eq!(names(&removal_of(&rig, &Origin::Table, "Good")), [path]);
    assert!(removal_of(&rig, &added("1"), "Nice").unlisted > 0);
}

#[test]
fn a_listed_removal_leaves_what_a_script_only_moved_there() {
    let paths = ["/3ds/Good/a.3dsx", "/3ds/Good/b.3dsx"];
    let listed = |rig: &Rig| {
        let noted = rig.store.noted().unwrap();
        let removal = Removal::listed(rig.fs.as_ref(), rig.system.as_ref(), &noted, "Good", &paths, &[]).unwrap();
        (removal.files.into_iter().map(|file| file.path).collect::<Vec<_>>(), removal.moved)
    };
    let moves = [("/roms/a", paths[0], false), ("/roms", "/3ds/Good", true)];
    let apps = [(Origin::Table, "Good"), (Origin::Table, "Other"), (added("1"), "Good")];
    for ((from, to, is_folder), (origin, app)) in moves.into_iter().flat_map(|step| apps.clone().map(|app| (step, app)))
    {
        for is_cut in [true, false] {
            let rig = rig("listed-moved");
            // The card as a cut, or the end, leaves it.
            rig.put(&paths[0][1..], "mine");
            let mut placed = Placed::default();
            // A whole run that placed nothing is not noted.
            placed.add_file("/3ds/good.cfg", false, NONE);
            if is_cut {
                placed.announce_move(from, to, false, is_folder);
            } else {
                placed.moved(from, to, false, is_folder);
            }
            let (app, script) = (app.into(), "a".into());
            let run = Installed {
                is_unfinished: is_cut,
                origin: origin.clone(),
                app,
                script,
                placed,
                ..Installed::default()
            };
            rig.store.notes.add(rig.fs.as_ref(), &rig.state, run).unwrap();
            let moved = Moved { from: from.into(), to: to.into() };
            assert_eq!(listed(&rig), (vec![], vec![moved]), "{from} by {origin:?}");
            // The app's own file there goes, and its other one.
            place(&rig, &Origin::Table, "Good", paths[0], "good");
            assert_eq!(listed(&rig).0, [paths[0]], "{from} by {origin:?}");
        }
    }
}

#[test]
fn a_run_too_large_to_list_is_noted_by_its_folders() {
    let rig = rig("note-large");
    place(&rig, &Origin::Table, "Other", "/3ds/other.3dsx", "x");
    let folder = "d".repeat(200);
    rig.put(&format!("{folder}/7"), "x");
    let mut placed = Placed::default();
    placed.add_folder(&format!("/{folder}"));
    (0..5200).for_each(|at| placed.add_file(&format!("/{folder}/{at}"), false, NONE));
    let run = Installed { app: "Sample".into(), script: "a".into(), when: 1, placed, ..Installed::default() };
    rig.store.notes.add(rig.fs.as_ref(), &rig.state, run).unwrap();
    assert_eq!(apps(&rig), [(Origin::Table, "Sample".into()), (Origin::Table, "Other".into())]);
    let runs = rig.store.noted().unwrap();
    assert_eq!((runs.installed[0].placed.unlisted(), runs.installed[0].placed.files().count()), (5200, 0));
    let removal = removal_of(&rig, &Origin::Table, "Sample");
    assert_eq!((removal.unlisted, removal.files.len(), removal.folders.len()), (5200, 0, 0));
    // What it did not list is still no other app's.
    let listed = [format!("/{folder}/7")];
    let row = Removal::listed(rig.fs.as_ref(), rig.system.as_ref(), &runs, "Other", &[&listed[0]], &[]);
    assert!(row.unwrap().files.is_empty());
}

#[test]
fn a_note_too_large_is_set_aside_and_begun_anew() {
    let rig = rig("note-bad");
    place(&rig, &Origin::Table, "One", "/a", "x");
    let path = rig.root.join(&STORE_FILE[1..]);
    for _ in 0..2 {
        let mut text = std::fs::read(&path).unwrap();
        text.resize(NOTE_LIMIT + 1, b'\n');
        std::fs::write(&path, text).unwrap();
        assert!(apps(&rig).is_empty());
        assert_eq!(std::fs::metadata(path.with_extension("bad")).unwrap().len(), NOTE_LIMIT as u64 + 1);
        place(&rig, &Origin::Table, "Two", "/b", "x");
        assert_eq!(apps(&rig), [(Origin::Table, "Two".into())]);
    }
}

#[test]
fn a_title_two_apps_hold_is_offered_by_neither() {
    let rig = rig("shared-title");
    rig.system.add_title(Title { id: TITLE, media: Some(Media::Sd), ..Title::default() });
    rig.run(&[("mkdir", &["directory", "/a"])]).unwrap();
    let run = |origin: &str| format!("run\t{origin}\tSample\ta\tv1\t2026-01-01\t5\n=\t{TITLE:016X}\n");
    let write = |text: &str| crate::card::write_whole(rig.fs.as_ref(), STORE_FILE, text.as_bytes()).unwrap();
    write(&[run(""), run("@1")].concat());
    for origin in [Origin::Table, added("1")] {
        assert_eq!(removal_of(&rig, &origin, "Sample").titles, [0; 0]);
    }
    write(&run("@1"));
    assert_eq!(removal_of(&rig, &added("1"), "Sample").titles, [TITLE]);
}

#[test]
fn a_noted_title_the_system_needs_is_never_offered() {
    let rig = rig("note-titles");
    let [menu, module, game] = [0x0004_0030_0000_8F02, 0x0004_0010_0002_1000, TITLE];
    for id in [menu, module, game] {
        let media = Some(crate::title_id::media_for(id));
        rig.system.add_title(Title { id, media, name: "Title".into(), ..Title::default() });
    }
    assert_eq!(crate::title_id::media_for(menu), Media::Nand);
    rig.run(&[("mkdir", &["directory", "/a"])]).unwrap();
    let text = format!("run\t\tSample\ta\tv1\t2026-01-01\t5\n=\t{menu:016X}\n=\t{module:016X}\n=\t{game:016X}\n");
    crate::card::write_whole(rig.fs.as_ref(), STORE_FILE, text.as_bytes()).unwrap();
    assert_eq!(removal_of(&rig, &Origin::Table, "Sample").titles, [game]);
    let row =
        Removal::listed(rig.fs.as_ref(), rig.system.as_ref(), &Noted::default(), "Sample", &[], &[menu, module, game]);
    assert_eq!(row.unwrap().titles, [game]);
}

#[test]
fn a_version_is_noted_as_it_is_shown() {
    let rig = rig("note-version");
    let shown = words::named(&format!("{} beta", "1".repeat(words::MOST_NAME_BYTES - 1)));
    let steps =
        [("mkdir", &["directory", "/a"][..]), ("downloadFile", &["file", "https://example.com/a", "output", "/a/b"])];
    rig.serve("/a", b"a");
    rig.end(&rig.start(Order { version: shown.clone(), ..order("Sample", "a", &steps) })).unwrap();
    assert_eq!(rig.store.noted().unwrap().installed[0].version, shown);
}
