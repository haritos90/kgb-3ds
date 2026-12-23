//! What a removal finds and leaves on the card.

use super::card::{place, removal_of};
use super::*;

fn names(removal: &Removal) -> Vec<&str> {
    removal.files.iter().map(|file| file.path.as_str()).collect()
}

#[test]
fn a_removal_leaves_what_another_app_placed_since_it_was_read() {
    let paths = ["/3ds/shared.bin", "/3ds/own.bin"];
    for other in [Origin::Table, Origin::Added("1".into())] {
        let rig = rig("removal-since");
        paths.iter().for_each(|path| place(&rig, &Origin::Table, "One", path, "one"));
        let noted = rig.store.noted().unwrap();
        let row = Removal::listed(rig.fs.as_ref(), rig.system.as_ref(), &noted, "One", &paths, &[]).unwrap();
        let read = removal_of(&rig, &Origin::Table, "One");
        assert_eq!((names(&read).len(), names(&row)), (2, paths.to_vec()));
        place(&rig, &other, "Two", paths[0], "two");
        for removal in [read, row] {
            rig.store.remove(&removal, Reach::Anywhere, true).unwrap();
            assert_eq!(rig.card(), ["3ds/shared.bin=two"], "{other:?}");
        }
        assert_eq!(names(&removal_of(&rig, &other, "Two")), [paths[0]]);
        assert_eq!(names(&removal_of(&rig, &Origin::Table, "One")), [""; 0]);
    }
}

#[test]
fn a_removal_deletes_nothing_while_the_notes_cannot_be_read() {
    let rig = rig("removal-unread");
    place(&rig, &Origin::Table, "One", "/3ds/own.bin", "one");
    let removal = removal_of(&rig, &Origin::Table, "One");
    // A folder in its place reads as no file.
    rig.fs.remove_file(STORE_FILE).unwrap();
    rig.fs.mkdir(STORE_FILE).unwrap();
    assert!(rig.store.remove(&removal, Reach::Anywhere, true).is_err());
    assert!(rig.card().iter().any(|file| file == "3ds/own.bin=one"), "{:?}", rig.card());
}

#[test]
fn a_macs_metadata_takes_no_other_file_from_undo() {
    let rig = rig("removal-junk");
    let [theme, metadata] = ["/3ds/own/theme.bin", "/3ds/own/.DS_Store"];
    place(&rig, &Origin::Table, "One", metadata, "x");
    let only = removal_of(&rig, &Origin::Table, "One");
    assert!(!only.is_kept(&rig.state), "undo holds none of it");
    place(&rig, &Origin::Table, "One", theme, "theme");
    let removal = removal_of(&rig, &Origin::Table, "One");
    assert!(removal.is_kept(&rig.state));
    rig.store.remove(&removal, Reach::Anywhere, false).unwrap();
    assert!(!rig.card().iter().any(|file| file.starts_with("3ds/own")), "{:?}", rig.card());
    let undo = undo::entries(rig.fs.as_ref(), &rig.state).unwrap();
    let kept: Vec<&str> = undo.iter().flat_map(|entry| &entry.items).map(|item| item.path.as_str()).collect();
    assert_eq!(kept, [theme]);
}

#[test]
fn a_removal_names_only_folders_that_it_empties() {
    let rig = rig("removal-folders");
    let folders = ["/3ds/own", "/3ds/own/a", "/3ds/own/a/b", "/3ds/own/c"];
    rig.serve("/x", b"one");
    let made = folders.map(|folder| ["directory", folder]);
    let mut steps: Vec<Line<'_>> = made.iter().map(|folder| ("mkdir", &folder[..])).collect();
    steps.push(("downloadFile", &["file", "https://example.com/x", "output", "/3ds/own/a/b/own.bin"]));
    rig.end(&rig.start(order("One", "folders", &steps))).unwrap();
    let named = || removal_of(&rig, &Origin::Table, "One").folders;
    assert_eq!(named(), folders);
    // A person's file keeps its folder and those around it.
    rig.put("3ds/own/a/save.bin", "mine");
    assert_eq!(named(), folders[2..]);
    rig.fs.remove_dir(folders[3]).unwrap();
    let removal = removal_of(&rig, &Origin::Table, "One");
    assert_eq!(removal.folders, folders[2..3]);
    rig.store.remove(&removal, Reach::Anywhere, true).unwrap();
    assert_eq!(rig.card(), ["3ds/own/a/save.bin=mine"]);
}

#[test]
fn what_stays_is_told_apart_from_nothing_there() {
    let rig = rig("removal-gone");
    place(&rig, &Origin::Table, "One", "/boot.3dsx", "menu");
    place(&rig, &Origin::Table, "One", "/3ds/own.bin", "one");
    let read = || {
        let removal = removal_of(&rig, &Origin::Table, "One");
        (removal.is_empty(), removal.is_gone(), removal.left)
    };
    let left = vec!["/boot.3dsx".to_string()];
    assert_eq!(read(), (false, false, left.clone()));
    rig.fs.remove_file("/3ds/own.bin").unwrap();
    assert_eq!(read(), (true, false, left));
    rig.fs.remove_file("/boot.3dsx").unwrap();
    assert_eq!(read(), (true, true, Vec::new()));
}
