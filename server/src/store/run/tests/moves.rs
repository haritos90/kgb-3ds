//! What a script moved but never placed.

use super::*;
use crate::state::Reach;
use crate::store::note::Noted;
use crate::store::tests::Line;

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
    assert_eq!(told.moved, [moved("/other/a.sfc", "/3ds/Sample/a.sfc"), moved("/roms", "/other")]);
    rig.store.remove(&told, Reach::Anywhere, false).unwrap();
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
    // So does a folder it made, with what is inside.
    rig.serve("/a.zip", &zip(&[("s/one", b"1")]));
    let unpack = ("extractFile", &["file", "/a.zip", "input", "", "output", "/"][..]);
    rig.run(&[ARCHIVE, unpack, DELETE_ARCHIVE]).unwrap();
    rig.run(&[("move", &["old", "/s", "new", "/t"])]).unwrap();
    let told = removal(&rig);
    assert_eq!((leaving(&told), told.moved.len()), (vec![("/b.3dsx", false), ("/t/one", false)], 0));
}

#[test]
fn a_move_that_fails_leaves_a_noted_path_to_its_app() {
    let rig = rig_at("moved-failed", once(Act::Fail, |op| matches!(op, Op::Rename("/roms/a", _))));
    rig.put("roms/a", "mine");
    rig.serve("/a.3dsx", b"program");
    rig.end(&rig.start(order("Other", "other", &[DOWNLOAD]))).unwrap();
    let onto = ("move", &["old", "/roms/a", "new", "%3DSX%/Sample/a.3dsx"][..]);
    assert_eq!(rig.failure(&[onto]), Failure::AccessDenied);
    let noted = rig.store.noted().unwrap();
    let told = Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &noted, &Origin::Table, "Other").unwrap();
    assert_eq!(
        (leaving(&told), rig.card()),
        (vec![("/3ds/Sample/a.3dsx", false)], vec!["3ds/Sample/a.3dsx=program".into(), "roms/a=mine".into()])
    );
}

#[test]
fn a_yes_to_a_move_is_none_to_what_takes_the_file_after() {
    let file = ("move", &["old", "/mine", "new", "/t/b"][..]);
    let folder = ("move", &["old", "/saves", "new", "/t"][..]);
    let fetch = ("downloadFile", &["file", "https://example.com/new", "output", "/t/b"][..]);
    let delete = ("deleteFile", &["file", "/t/b"][..]);
    let unpack = extract(&["file", "/a.zip", "input", "^b", "output", "/t/b"]);
    let onto = ("move", &["old", "/other", "new", "/t/b"][..]);
    let cases: [(&str, &str, Vec<Line<'_>>); 5] = [
        ("deleted", "mine", vec![file, delete]),
        ("deleted-inside", "saves/b", vec![folder, delete]),
        ("fetched-over", "mine", vec![file, fetch]),
        ("unpacked-over", "mine", vec![ARCHIVE, file, unpack, DELETE_ARCHIVE]),
        ("moved-over", "mine", vec![file, onto]),
    ];
    for origin in [Origin::Table, Origin::Added("1".into())] {
        for (test, path, steps) in &cases {
            let rig = rig(&format!("moved-then-{test}-{}", origin.is_signed()));
            rig.serve("/new", b"new");
            rig.serve("/a.zip", &zip(&[("b", b"new")]));
            rig.put(path, "mine");
            rig.put("other", "other");
            let named = vec!["/mine".into(), "/saves".into(), "/saves/b".into(), "/other".into(), "/t".into()];
            let start = |gone: Vec<String>| {
                let order = Order { origin: origin.clone(), named: named.clone(), gone, ..order("Sample", "a", steps) };
                rig.start_unnamed(order)
            };
            let follow = start(Vec::new());
            let Ask::Theirs(asked) = answer(&follow, false) else { panic!("{test}: another question") };
            assert_eq!(asked.first.iter().map(|held| held.path.as_str()).collect::<Vec<_>>(), ["/t/b"], "{test}");
            assert_eq!(rig.end(&follow), Err(Fault::cancelled()), "{test}");
            assert!(rig.card().contains(&"t/b=mine".into()), "{test}");
            // Once the sheet told of it, nothing is asked.
            std::fs::remove_dir_all(rig.root.join("t")).unwrap();
            rig.put(path, "mine");
            assert_eq!(rig.end(&start(vec![format!("/{path}")])), Ok(()), "{test}");
            assert!(!rig.card().iter().any(|line| line.ends_with("=mine")), "{test}");
        }
    }
}

#[test]
fn a_yes_to_a_move_is_none_to_an_archive_before_it() {
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/app/"]);
    let cases = [("file", ["old", "/app/x", "new", "/3ds/x"]), ("folder", ["old", "/app", "new", "/3ds/app"])];
    for origin in [Origin::Table, Origin::Added("1".into())] {
        for (test, fields) in &cases {
            let rig = rig(&format!("unpacked-then-moved-{test}-{}", origin.is_signed()));
            rig.serve("/a.zip", &zip(&[("x", b"new")]));
            rig.put("app/x", "mine");
            let steps = [ARCHIVE, unpack, DELETE_ARCHIVE, ("move", &fields[..])];
            let start = |gone: Vec<String>| {
                let named = vec![fields[1].to_string()];
                rig.start_unnamed(Order { origin: origin.clone(), named, gone, ..order("Sample", "a", &steps) })
            };
            let follow = start(Vec::new());
            let Ask::Theirs(asked) = answer(&follow, false) else { panic!("{test}: another question") };
            assert_eq!(asked.first.iter().map(|held| held.path.as_str()).collect::<Vec<_>>(), ["/app/x"], "{test}");
            assert_eq!((rig.end(&follow), rig.card()), (Err(Fault::cancelled()), vec!["app/x=mine".into()]), "{test}");
            // Once the sheet told of it, nothing is asked.
            assert_eq!(rig.end(&start(vec!["/app/x".into()])), Ok(()), "{test}");
            assert!(!rig.card().iter().any(|line| line.ends_with("=mine")), "{test}");
        }
    }
}

#[test]
fn undo_brings_back_a_file_an_archive_covered_before_it_moved() {
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/app/"]);
    let cases = [("file", ["old", "/app/x", "new", "/3ds/x"]), ("folder", ["old", "/app", "new", "/3ds/app"])];
    for (test, fields) in &cases {
        for is_newest_first in [true, false] {
            let rig = rig(&format!("undone-after-move-{test}-{is_newest_first}"));
            rig.serve("/a.zip", &zip(&[("x", b"new")]));
            rig.put("app/x", "mine");
            rig.run(&[ARCHIVE, unpack, DELETE_ARCHIVE, ("move", &fields[..])]).unwrap();
            assert!(!rig.card().iter().any(|line| line.ends_with("=mine")), "{test}");
            let mut entries: Vec<u32> =
                undo::entries(rig.fs.as_ref(), &rig.state).unwrap().iter().map(|entry| entry.id).collect();
            assert_eq!(entries.len(), 2, "{test}: the old file, and the move");
            if is_newest_first {
                entries.reverse();
            }
            for entry in entries {
                undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
            }
            let card = rig.card();
            assert_eq!(card.iter().filter(|line| line.ends_with("=mine")).count(), 1, "{test}: {card:?}");
            assert!(!is_newest_first || card.contains(&"app/x=mine".into()), "{test}: {card:?}");
        }
    }
}

#[test]
fn a_file_moved_into_a_folder_that_was_kept_is_asked_about() {
    let other = ("downloadFile", &["file", "https://example.com/b.zip", "output", "/b.zip"][..]);
    let delete_other = ("deleteFile", &["file", "/b.zip"][..]);
    let one = extract(&["file", "/a.zip", "input", "", "output", "/t/"]);
    let two = extract(&["file", "/b.zip", "input", "", "output", "/t/"]);
    let remove = ("rmdir", &["directory", "/t"][..]);
    let folder = ("move", &["old", "/saves", "new", "/t"][..]);
    let file = ("move", &["old", "/mine", "new", "/t/b"][..]);
    for origin in [Origin::Table, Origin::Added("1".into())] {
        for (test, moves) in [("folder", folder), ("file", file)] {
            let rig = rig(&format!("moved-then-kept-{test}-{}", origin.is_signed()));
            rig.serve("/a.zip", &zip(&[("b", b"new")]));
            rig.serve("/b.zip", &zip(&[("c", b"new")]));
            for path in ["mine", "saves/b", "saves/c"] {
                rig.put(path, "mine");
            }
            let steps = [ARCHIVE, other, moves, remove, one, two, DELETE_ARCHIVE, delete_other];
            let mut order = Order { origin: origin.clone(), ..order("Sample", "a", &steps) };
            order.named = vec!["/saves".into(), "/mine".into()];
            order.gone = order.plan.gone(|path| matches!(path, "/saves" | "/t"));
            assert!(order.gone.iter().any(|gone| gone == moves.1[1]), "{test}: {:?}", order.gone);
            let follow = rig.start_unnamed(order);
            assert_eq!(answer(&follow, false), Ask::Remove(listed(&["/t"])), "{test}");
            // The second archive too, though the first filled the folder.
            for path in if test == "folder" { &["/t/b", "/t/c"][..] } else { &["/t/b"] } {
                let Ask::Theirs(asked) = answer(&follow, true) else { panic!("{test}: another question") };
                assert_eq!(asked.first.iter().map(|held| held.path.as_str()).collect::<Vec<_>>(), [*path], "{test}");
            }
            assert_eq!(rig.end(&follow), Ok(()), "{test}");
        }
    }
}

#[test]
fn an_added_store_names_a_moved_file_in_a_folder_that_goes() {
    let rig = rig("moved-then-removed-around");
    rig.put("mine", "mine");
    let steps = [("move", &["old", "/mine", "new", "/t/b"][..]), ("rmdir", &["directory", "/t"][..])];
    let order = Order { origin: Origin::Added("1".into()), ..order("Sample", "a", &steps) };
    let follow = rig.start_unnamed(Order { named: vec!["/mine".into()], ..order });
    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/t"])));
    let Ask::Theirs(asked) = answer(&follow, false) else { panic!("another question") };
    assert_eq!(asked.first.iter().map(|held| held.path.as_str()).collect::<Vec<_>>(), ["/t/b"]);
    assert_eq!((rig.end(&follow), rig.card()), (Err(Fault::cancelled()), vec!["t/b=mine".into()]));
}

#[test]
fn a_moved_path_the_note_misspells_is_not_told() {
    let rig = rig("moved-misspelled");
    rig.put("b", "mine");
    for (from, to, told) in [("/a", "/b", 1), ("/c/../a", "/b", 0), ("/a", "/c/../b", 0)] {
        let note = format!("run\t\tSample\tSample.zip\tv1.0\t2026-05-01\t7\n>\t{from}\t{to}\n");
        rig.put(STORE_FILE.trim_start_matches('/'), &note);
        assert_eq!(removal(&rig).moved.len(), told, "{from} {to}");
    }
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

#[test]
fn nothing_stays_noted_of_a_removed_app() {
    let steps = [DOWNLOAD, ("move", &["old", "/roms/a", "new", "/b"]), ("deleteFile", &["file", "/none"])];
    // One run ends well, one fails at its last step.
    for steps in [&steps[..2], &steps] {
        let rig = rig("moved-removed");
        rig.put("roms/a", "mine");
        rig.serve("/a.3dsx", b"program");
        assert_eq!(rig.run(steps).is_ok(), steps.len() == 2);
        rig.store.remove(&removal(&rig), Reach::Anywhere, false).unwrap();
        assert_eq!((rig.card(), rig.store.noted().unwrap()), (vec!["b=mine".into(), "roms/".into()], Noted::default()));
    }
}

#[test]
fn a_file_moved_onto_a_noted_path_is_no_apps() {
    let delete = ("deleteFile", &["file", "%3DSX%/Sample/a.3dsx"][..]);
    let put = ("move", &["old", "/roms/a", "new", "%3DSX%/Sample/a.3dsx"][..]);
    let store = || Origin::Added("https://example.org/store".into());
    // By this script, another, another app, another store, the run.
    let earlier = [
        Some((Origin::Table, "Sample", "Sample.zip")),
        Some((Origin::Table, "Sample", "other")),
        Some((Origin::Table, "Other", "other")),
        Some((store(), "Sample", "Sample.zip")),
        None,
    ];
    for (at, noted) in earlier.into_iter().enumerate() {
        let rig = rig(&format!("moved-onto-{at}"));
        rig.put("roms/a", "mine");
        rig.serve("/a.3dsx", b"program");
        let steps = match noted.clone() {
            Some((origin, app, script)) => {
                rig.end(&rig.start(Order { origin, ..order(app, script, &[DOWNLOAD]) })).unwrap();
                vec![delete, put]
            }
            None => vec![DOWNLOAD, delete, put],
        };
        rig.run(&steps).unwrap();
        for (origin, app) in [(Origin::Table, "Sample"), (Origin::Table, "Other"), (store(), "Sample")] {
            let noted = rig.store.noted().unwrap();
            let told = Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &noted, &origin, app).unwrap();
            assert_eq!(leaving(&told), [], "{noted:?}");
            rig.store.remove(&told, Reach::Anywhere, false).unwrap();
        }
        assert!(rig.card().contains(&"3ds/Sample/a.3dsx=mine".into()), "{noted:?}: {:?}", rig.card());
    }
}
