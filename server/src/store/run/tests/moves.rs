//! What a script moved but never placed.

use super::*;
use crate::state::Reach;

#[test]
fn a_file_the_script_only_moved_is_told_and_never_removed() {
    let rig = rig("moved");
    rig.put("roms/a.sfc", "my game");
    rig.serve("/a.3dsx", b"program");
    let folder = ("move", &["old", "/roms", "new", "/other"][..]);
    rig.run(&[DOWNLOAD, folder]).unwrap();
    let told = removal(&rig);
    assert_eq!(
        (leaving(&told), &told.moved[..]),
        (vec![("/3ds/Sample/a.3dsx", false)], &[moved("/roms", "/other")][..])
    );
    // A second move still tells where it was first.
    let file = ("move", &["old", "/other/a.sfc", "new", "/3ds/Sample/a.sfc"][..]);
    rig.run(&[DOWNLOAD, file]).unwrap();
    let told = removal(&rig);
    assert_eq!(leaving(&told), [("/3ds/Sample/a.3dsx", false)]);
    assert!(told.moved.contains(&moved("/other/a.sfc", "/3ds/Sample/a.sfc")), "{told:?}");
    rig.store.remove(&told, Reach::Anywhere, false);
    assert_eq!(rig.card(), ["3ds/Sample/a.sfc=my game", "other/"]);
}

#[test]
fn an_apps_own_file_stays_its_own_wherever_it_moves() {
    let rig = rig("moved-own");
    rig.serve("/a.3dsx", b"program");
    rig.run(&[DOWNLOAD]).unwrap();
    rig.run(&[("move", &["old", "%3DSX%/Sample/a.3dsx", "new", "/b.3dsx"])]).unwrap();
    let told = removal(&rig);
    assert_eq!((leaving(&told), told.moved.len()), (vec![("/b.3dsx", false)], 0));
    assert_eq!(rig.store.noted().unwrap().unfinished, []);
}

#[test]
fn a_moved_file_put_back_is_not_told() {
    let rig = rig("moved-back");
    rig.put("roms/a", "mine");
    rig.serve("/a.3dsx", b"program");
    rig.run(&[DOWNLOAD, ("move", &["old", "/roms/a", "new", "/b"])]).unwrap();
    assert_eq!(removal(&rig).moved, [moved("/roms/a", "/b")]);
    std::fs::rename(rig.root.join("b"), rig.root.join("roms/a")).unwrap();
    assert_eq!(removal(&rig).moved, []);
}
