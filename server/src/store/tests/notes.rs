//! What one app's note says of another's.

use super::card::{apps, place, removal_of};
use super::*;
use crate::platform::{Media, Title};
use crate::storage::STORE_FILE;

const NOTE_LIMIT: usize = 1 << 20;

fn added(store: &str) -> Origin {
    Origin::Added(store.into())
}

fn names(removal: &Removal) -> Vec<&str> {
    removal.files.iter().map(|file| file.path.as_str()).collect()
}

#[test]
fn a_removal_leaves_what_another_app_placed_since() {
    let rig = rig("covered-by-another");
    place(&rig, &Origin::Table, "One", "/luma/plugins/p.3gx", "one");
    place(&rig, &Origin::Table, "One", "/luma/plugins/q.3gx", "one");
    place(&rig, &Origin::Table, "Two", "/luma/plugins/P.3gx", "two");
    assert_eq!(names(&removal_of(&rig, &Origin::Table, "One")), ["/luma/plugins/q.3gx"]);
    assert_eq!(names(&removal_of(&rig, &Origin::Table, "Two")), ["/luma/plugins/P.3gx"]);
    // Nothing of the first is left.
    place(&rig, &Origin::Table, "Two", "/luma/plugins/q.3gx", "two");
    assert_eq!(apps(&rig), [(Origin::Table, "Two".into())]);
}

#[test]
fn a_store_never_speaks_for_another_stores_app() {
    let rig = rig("two-stores");
    let (table, first, second) = (Origin::Table, added("1"), added("2"));
    for (origin, path) in [(&table, "/3ds/good.3dsx"), (&first, "/3ds/first.3dsx"), (&second, "/3ds/good.3dsx")] {
        place(&rig, origin, "Sample", path, "x");
    }
    let all = [&second, &first, &table].map(|origin| (origin.clone(), "Sample".to_string()));
    assert_eq!(apps(&rig), all);
    // What two of them hold, neither removal takes.
    assert!(removal_of(&rig, &table, "Sample").is_empty() && removal_of(&rig, &second, "Sample").is_empty());
    let row = Removal::listed(
        rig.fs.as_ref(),
        rig.system.as_ref(),
        &rig.store.noted().unwrap(),
        "Sample",
        &["%3DSX%/good.3dsx", "%3DSX%/first.3dsx"],
        &[],
    );
    assert!(row.unwrap().is_empty());
    let removal = removal_of(&rig, &first, "Sample");
    assert_eq!((names(&removal), &removal.origin), (vec!["/3ds/first.3dsx"], &first));
    rig.store.remove(&removal, Reach::Anywhere, false);
    assert_eq!(apps(&rig), [all[0].clone(), all[2].clone()]);
    // The last app that holds a file takes it.
    rig.store.remove(&removal_of(&rig, &second, "Sample"), Reach::Anywhere, false);
    assert_eq!((apps(&rig), rig.card().len()), (vec![all[2].clone()], 1));
    assert_eq!(names(&removal_of(&rig, &table, "Sample")), ["/3ds/good.3dsx"]);
}

#[test]
fn a_run_too_large_to_list_is_noted_by_its_folders() {
    let rig = rig("note-large");
    place(&rig, &Origin::Table, "Other", "/3ds/other.3dsx", "x");
    let folder = "d".repeat(200);
    rig.put(&format!("{folder}/7"), "x");
    let mut placed = Placed::default();
    placed.add_folder(&format!("/{folder}"));
    (0..5200).for_each(|at| placed.add_file(&format!("/{folder}/{at}"), false));
    let run = Installed { app: "Sample".into(), script: "a".into(), when: 1, placed, ..Installed::default() };
    rig.store.notes.add(rig.fs.as_ref(), &rig.state, run).unwrap();
    assert_eq!(apps(&rig), [(Origin::Table, "Sample".into()), (Origin::Table, "Other".into())]);
    let runs = rig.store.noted().unwrap();
    assert_eq!((runs.installed[0].placed.unlisted(), runs.installed[0].placed.files().count()), (5200, 0));
    let removal = removal_of(&rig, &Origin::Table, "Sample");
    assert_eq!((removal.unlisted, removal.files.len(), removal.folders.len()), (5200, 0, 1));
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
