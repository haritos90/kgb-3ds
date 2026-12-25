//! Scripts of a store that no key vouches for.

use super::*;

const UNPACK: (&str, &[&str]) = ("extractFile", &["file", "/a.zip", "input", "", "output", "/"]);

/// `steps` as an added store offers them.
fn unsigned(steps: &[(&str, &[&str])]) -> Order {
    Order { origin: Origin::Added("https://example.org/store".into()), ..order("Sample", "a", steps) }
}

fn refused(path: &str) -> Fault {
    Fault { failure: Failure::ScriptUnsigned, detail: Some(path.into()) }
}

#[test]
fn a_script_that_names_a_start_up_file_is_never_queued() {
    let rig = rig("unsigned-named");
    let steps = [("downloadFile", &["file", "https://example.com/a", "output", "/boot.firm"][..])];
    assert_eq!(rig.store.queue(unsigned(&steps), None).err(), Some(refused("/boot.firm")));
    assert!(rig.store.runs().is_empty() && rig.system.sites.asked().is_empty());
}

#[test]
fn an_archive_that_reaches_a_start_up_file_lands_nothing_and_asks_nothing() {
    let rig = rig("unsigned-archive");
    rig.put("boot.firm", "good");
    for member in [
        "boot.firm",
        "luma/config.ini",
        "gm9/x",
        "luma/titles/0004003000008F02/code.ips",
        "luma/titles/000400000F3D5E00/code.ips",
        "luma/plugins/000400000F3D5E00/a.3gx",
        "luma/plugins/a.3gx",
        "luma/plugins/default.3gx",
        "luma/plugins/USER_PARAM.BIN",
    ] {
        rig.serve("/a.zip", &zip(&[("3ds/", b""), ("3ds/a", b"a"), (member, b"other"), ("z", b"z")]));
        let follow = rig.start(unsigned(&[ARCHIVE, UNPACK, DELETE_ARCHIVE]));
        assert_eq!(rig.end(&follow), Err(refused(&format!("/{member}"))), "{member}");
        assert_eq!((rig.card(), rig.undone().len()), (vec!["boot.firm=good".into()], 0), "{member}");
    }
    rig.serve("/a.zip", &zip(&[("3ds/a", b"a"), ("luma/titles/0004000000000100/code.ips", b"patch")]));
    let follow = rig.start(unsigned(&[ARCHIVE, UNPACK, DELETE_ARCHIVE]));
    assert_eq!((rig.end(&follow), rig.card().len()), (Ok(()), 3));
}

#[test]
fn a_folder_with_a_start_up_file_inside_neither_goes_nor_moves() {
    let rig = rig("unsigned-inside");
    rig.put("tools/a.firm", "mine");
    let steps: [(&str, &[&str]); 2] =
        [("rmdir", &["directory", "/tools"]), ("move", &["old", "/tools", "new", "/other"])];
    for (step, path) in steps.into_iter().zip(["/tools/a.firm", "/other/a.firm"]) {
        let follow = rig.start(unsigned(&[step]));
        assert_eq!(rig.end(&follow), Err(refused(path)), "{step:?}");
        assert_eq!(rig.card(), ["tools/a.firm=mine"]);
    }
}

#[test]
fn no_folder_brings_or_takes_a_file_kept_from_unsigned_stores() {
    let move_in: (&str, &[&str]) = ("move", &["old", "/pack", "new", "/luma/plugins"]);
    let move_out: (&str, &[&str]) = ("move", &["old", "/luma/plugins", "new", "/pack"]);
    let remove: (&str, &[&str]) = ("rmdir", &["directory", "/luma/plugins"]);
    let cases = [("pack", move_in), ("luma/plugins", move_out), ("luma/plugins", remove)];
    for (at, (folder, step)) in cases.into_iter().enumerate() {
        for file in ["a.3gx", "default.3gx", "user_param.bin", "000400000F3D5E00/a.3gx"] {
            let rig = rig(&format!("unsigned-own-{at}"));
            rig.put(&format!("{folder}/{file}"), "code");
            let before = rig.card();
            let ended = rig.end(&rig.start(unsigned(&[step])));
            assert_eq!(ended, Err(refused(&format!("/luma/plugins/{file}"))), "{step:?}");
            assert_eq!(rig.card(), before, "{step:?}");
        }
    }
}

#[test]
fn an_unsigned_script_asks_what_any_script_asks() {
    let rig = rig("unsigned-asks");
    rig.put("tools/a", "mine");
    let follow = rig.start(unsigned(&[("rmdir", &["directory", "/tools"])]));
    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/tools"])));
    assert_eq!((rig.end(&follow), rig.card().len()), (Ok(()), 0));
    // A screen can say whose words these are.
    assert!(!follow.origin.is_signed());
}
