//! What a run may write over once its sheet told.

use super::*;
use crate::store::Agreed;

/// An order unpacking `files` over `/s`, which its sheet named.
fn agreeing(rig: &Rig, files: &[&str], more: &[Line<'_>]) -> Order {
    rig.serve("/a.zip", &zip(&files.iter().map(|path| (*path, &b"new"[..])).collect::<Vec<_>>()));
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/"]);
    let steps = [&[ARCHIVE, unpack, DELETE_ARCHIVE], more].concat();
    let agreed = Agreed { folders: vec!["/s".into()], beside: vec!["/s/other/tool.nds".into(), "/s/tool.nds".into()] };
    Order { agreed, ..order("Sample", "a", &steps) }
}

#[test]
fn a_folder_the_sheet_named_is_asked_about_no_more() {
    let rig = rig("agreed-folder");
    let files = ["s/a", "s/b/c", "s/new", "s/toolbox"];
    for path in ["s/a", "s/b/c", "s/mine", "s/toolbox"] {
        rig.put(path, "mine");
    }
    rig.end(&rig.start_unnamed(agreeing(&rig, &files, &[]))).unwrap();
    assert_eq!(rig.card(), ["s/a=new", "s/b/c=new", "s/mine=mine", "s/new=new", "s/toolbox=new"]);
    let undone = rig.undone().concat();
    assert!(["/s/a", "/s/b/c"].iter().all(|path| undone.iter().any(|own| own == path)), "{undone:?}");
}

#[test]
fn a_folder_the_sheet_named_lets_nothing_else_go() {
    // Files beside the folder, other apps' in it, and deletions.
    let cases: [(&str, &str, &[Line<'_>]); 8] = [
        ("outside", "t/a", &[]),
        ("like-named", "s2/a", &[]),
        ("known-app", "s/other/data.bin", &[]),
        ("known-file", "s/tool.nds", &[]),
        // Named like the file that lies in the folder itself.
        ("known-save", "s/TOOL.sav", &[]),
        ("known-folder", "s/tool/data.bin", &[]),
        ("known-data", "s/tool-data/a", &[]),
        ("deleted", "s/mine", &[("deleteFile", &["file", "/s/mine"])]),
    ];
    for (test, path, more) in cases {
        let rig = rig(&format!("agreed-not-{test}"));
        rig.put("s/a", "mine");
        rig.put(path, "mine");
        let brought = if more.is_empty() { vec!["s/a", path] } else { vec!["s/a"] };
        let follow = rig.start_unnamed(agreeing(&rig, &brought, more));
        let Ask::Theirs(asked) = answer(&follow, false) else { panic!("{test}") };
        let asked: Vec<&str> = asked.first.iter().map(|held| held.path.as_str()).collect();
        assert_eq!(asked, [format!("/{path}")], "{test}");
        assert_eq!(rig.end(&follow), Err(Fault::cancelled()), "{test}");
        assert!(rig.card().contains(&format!("{path}=mine")), "{test}");
    }
}

#[test]
fn a_file_moved_out_of_the_named_folder_is_asked_about() {
    let rig = rig("agreed-moved");
    rig.put("s/mine", "mine");
    rig.serve("/a.zip", &zip(&[("a", b"new")]));
    let unpack = extract(&["file", "/a.zip", "input", "^a", "output", "/t/a"]);
    let steps = [ARCHIVE, ("move", &["old", "/s/mine", "new", "/t/a"]), unpack, DELETE_ARCHIVE];
    let agreed = Agreed { folders: vec!["/s".into()], beside: Vec::new() };
    let follow = rig.start_unnamed(Order { agreed, named: vec!["/s/mine".into()], ..order("Sample", "a", &steps) });
    let Ask::Theirs(asked) = answer(&follow, false) else { panic!("another question") };
    assert_eq!(asked.first.iter().map(|held| held.path.as_str()).collect::<Vec<_>>(), ["/t/a"]);
    assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
}

#[test]
fn a_program_the_console_starts_is_named_inside_the_folder_too() {
    let rig = rig("agreed-guarded");
    rig.put("s/a", "mine");
    rig.put("s/lamp.firm", "mine");
    let order = agreeing(&rig, &["s/a", "s/lamp.firm"], &[]);
    assert!(order.agreed.covers("/s/a") && !order.agreed.covers("/s/lamp.firm"));
    let follow = rig.start_unnamed(order);
    assert_eq!(answer(&follow, false), Ask::Guarded(listed(&["/s/lamp.firm"])));
    assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
    assert!(rig.card().contains(&"s/lamp.firm=mine".into()));
}

#[test]
fn a_folder_the_sheet_named_spares_no_store_and_no_loss() {
    let rig = rig("agreed-store");
    rig.serve("/new", b"good");
    good(&rig, &store("1"), &[("downloadFile", &["file", "https://example.com/new", "output", "/s/good"])]);
    let follow = rig.start_unnamed(agreeing(&rig, &["s/good"], &[]));
    let Ask::Theirs(asked) = answer(&follow, false) else { panic!("another question") };
    assert_eq!((asked.count, asked.placed), (1, 1));
    rig.end(&follow).unwrap_err();
    // Undo off: what goes is asked about by name.
    size_undo(&rig, 0);
    rig.put("s/a", "mine");
    let follow = rig.start_unnamed(agreeing(&rig, &["s/a"], &[]));
    assert_eq!(answer(&follow, false), Ask::Lost(listed(&["/s/a"])));
    assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
    assert!(rig.card().contains(&"s/a=mine".into()));
    // An added store's word is not enough.
    let added = Order { origin: store("2"), ..agreeing(&rig, &["s/a"], &[]) };
    let follow = rig.start_unnamed(added);
    assert!(matches!(answer(&follow, false), Ask::Theirs(_)));
    rig.end(&follow).unwrap_err();
}
