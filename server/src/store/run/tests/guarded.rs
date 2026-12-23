//! Start-up and system files are named, or asked about.

use super::*;

const FIRM: (&str, &[&str]) = ("downloadFile", &["file", "https://example.com/a.firm", "output", "/boot.firm"]);
const DELETE_FIRM: (&str, &[&str]) = ("deleteFile", &["file", "/boot.firm"]);
const SKIP: (&str, &[&str]) = ("skip", &["count", "1"]);
const UNPACK: (&str, &[&str]) = ("extractFile", &["file", "/a.zip", "input", "", "output", "/"]);

/// The guarded paths a script of `steps` names.
fn named(steps: &[(&str, &[&str])]) -> Vec<String> {
    order("Sample", "a", steps).plan.guarded().into_iter().map(Into::into).collect()
}

/// Asks nothing of `steps` until their first question.
fn asked(rig: &Rig, steps: &[(&str, &[&str])], is_yes: bool) -> (Ask, Result<()>) {
    let follow = rig.start(order("Sample", "a", steps));
    let ask = answer(&follow, is_yes);
    (ask, rig.end(&follow))
}

fn guarded(paths: &[&str]) -> Ask {
    Ask::Guarded(listed(paths))
}

#[test]
fn a_start_up_file_is_named_unless_every_run_deletes_it() {
    let rig = rig("firm-named");
    rig.put("boot.firm", "good");
    rig.serve("/a.firm", b"other");
    assert!(named(&[FIRM, DELETE_FIRM]).is_empty());
    rig.run(&[FIRM, DELETE_FIRM]).unwrap();
    assert_eq!(rig.card(), ["boot.firm=good"], "made once, deleted once: nothing lands");
    let no = ("promptMessage", &["message", "Install extras?", "count", "1"][..]);
    let two = ("skip", &["count", "2"][..]);
    let cases = [
        vec![FIRM, SKIP, DELETE_FIRM],
        vec![FIRM, DELETE_FIRM, FIRM],
        vec![FIRM, no, DELETE_FIRM],
        vec![two, FIRM, DELETE_FIRM, DELETE_FIRM],
    ];
    for steps in cases {
        assert_eq!(named(&steps), ["/boot.firm"], "{steps:?}");
    }
}

#[test]
fn a_moved_luma_folder_is_named_and_its_start_up_files_are_asked_about() {
    let rig = rig("luma-moved");
    rig.put("luma/config.ini", "mine");
    rig.put("luma/payloads/a.firm", "mine");
    rig.put("luma/splash.bin", "mine");
    let steps = [
        ("skip", &["count", "2"][..]),
        ("downloadFile", &["file", "https://example.com/x", "output", "/luma"][..]),
        ("deleteFile", &["file", "/luma"][..]),
        ("move", &["old", "/luma", "new", "/junk"][..]),
    ];
    assert_eq!(named(&steps), ["/luma"]);
    let wanted = guarded(&["/junk/payloads/a.firm", "/luma/config.ini", "/luma/payloads/a.firm"]);
    assert_eq!(asked(&rig, &steps, false), (wanted.clone(), Err(Fault::cancelled())));
    assert_eq!(rig.card().len(), 3);
    assert!(rig.root.join("luma/config.ini").exists());
    assert_eq!(asked(&rig, &steps, true), (wanted, Ok(())));
    assert!(!rig.root.join("luma").exists());
}

#[test]
fn a_removed_folder_lists_the_start_up_files_inside() {
    let rig = rig("firm-inside");
    rig.put("tools/a.firm", "mine");
    rig.put("tools/b.txt", "mine");
    let follow = rig.start(order("Sample", "a", &[("rmdir", &["directory", "/tools"])]));
    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/tools"])));
    assert_eq!(answer(&follow, false), guarded(&["/tools/a.firm"]));
    assert_eq!((rig.end(&follow), rig.card().len()), (Err(Fault::cancelled()), 2));
}

#[test]
fn a_system_titles_patch_is_asked_about_and_a_games_is_not() {
    let rig = rig("patches");
    rig.serve("/a.zip", &zip(&[("luma/titles/0004003000008F02/code.ips", b"patch")]));
    let steps = [ARCHIVE, UNPACK, DELETE_ARCHIVE];
    let menu = guarded(&["/luma/titles/0004003000008F02/code.ips"]);
    assert_eq!(asked(&rig, &steps, false), (menu, Err(Fault::cancelled())));
    assert!(rig.card().is_empty());
    rig.serve("/a.zip", &zip(&[("luma/titles/0004000000000100/code.ips", b"patch")]));
    assert_eq!(rig.run(&steps), Ok(()));
}

#[test]
fn the_homebrew_launcher_is_named() {
    assert_eq!(named(&[("deleteFile", &["file", "/boot.3dsx"])]), ["/boot.3dsx"]);
    assert_eq!(named(&[("move", &["old", "/3ds/boot.3dsx", "new", "/Boot.3dsx"])]), ["/Boot.3dsx"]);
    let rig = rig("launcher");
    rig.put("boot.3dsx", "launcher");
    rig.serve("/a.zip", &zip(&[("boot.3dsx", b"other")]));
    let steps = [ARCHIVE, UNPACK, DELETE_ARCHIVE];
    assert_eq!(asked(&rig, &steps, false), (guarded(&["/boot.3dsx"]), Err(Fault::cancelled())));
    assert_eq!(rig.card(), ["boot.3dsx=launcher"]);
}

#[test]
fn a_named_folder_speaks_only_for_what_is_extracted_into_it() {
    let rig = rig("folder-named");
    rig.put("luma/payloads/start_GodMode9.firm", "good");
    let firm: (&str, &[u8]) = ("luma/payloads/start_GodMode9.firm", b"other");
    let system: (&str, &[u8]) = ("luma/sysmodules/0004013000004002.ips", b"other");
    rig.serve("/a.zip", &zip(&[firm, ("luma/config.ini", b"other"), system]));
    let made = [("mkdir", &["directory", "/luma"][..]), ARCHIVE, UNPACK, DELETE_ARCHIVE];
    assert_eq!(named(&made), ["/luma"]);
    let (start, config) = ("/luma/payloads/start_GodMode9.firm", "/luma/config.ini");
    let all = guarded(&[start, config, "/luma/sysmodules/0004013000004002.ips"]);
    assert_eq!(asked(&rig, &made, false), (all, Err(Fault::cancelled())));
    // Extracted into the folder, only start-up files are asked about.
    let into = [ARCHIVE, extract(&["file", "/a.zip", "input", "^luma", "output", "/luma"]), DELETE_ARCHIVE];
    assert_eq!(asked(&rig, &into, false), (guarded(&[start, config]), Err(Fault::cancelled())));
    assert_eq!(rig.card(), ["luma/payloads/start_GodMode9.firm=good"]);
    // It covers no other folder that starts like it.
    let beside = [ARCHIVE, extract(&["file", "/a.zip", "input", "^luma/sys", "output", "/luma/sys"]), DELETE_ARCHIVE];
    assert_eq!(asked(&rig, &beside, false).0, guarded(&["/luma/sysmodules/0004013000004002.ips"]));
}

#[test]
fn an_answer_about_a_file_holds_for_one_change() {
    let rig = rig("asked-again");
    rig.serve("/a.zip", &zip(&[("boot.firm", b"new")]));
    let follow = rig.start(order("Sample", "a", &[ARCHIVE, UNPACK, UNPACK, DELETE_ARCHIVE]));
    assert_eq!(answer(&follow, true), guarded(&["/boot.firm"]));
    assert_eq!(answer(&follow, false), guarded(&["/boot.firm"]));
    assert_eq!((rig.end(&follow), rig.undone().len()), (Err(Fault::cancelled()), 0));
}

#[test]
fn a_folder_already_there_is_not_asked_about() {
    let rig = rig("folder-there");
    std::fs::create_dir_all(rig.root.join("luma/plugins")).unwrap();
    rig.serve("/a.zip", &zip(&[("luma/", b""), ("luma/plugins/", b""), ("luma/plugins/a.3gx", b"1")]));
    assert_eq!(rig.run(&[ARCHIVE, UNPACK, DELETE_ARCHIVE]), Ok(()));
    rig.serve("/a.zip", &zip(&[("luma/", b""), ("luma/new/", b"")]));
    assert_eq!(asked(&rig, &[ARCHIVE, UNPACK, DELETE_ARCHIVE], false).0, guarded(&["/luma/new"]));
}

#[test]
fn a_file_loaded_into_every_title_is_named_or_asked_about() {
    for file in ["default.3gx", "user_param.bin", "USER_PARAM.BIN"] {
        let (rig, at) = (rig(&format!("every-title-{file}")), format!("/luma/plugins/{file}"));
        let fetch = ("downloadFile", &["file", "https://example.com/a", "output", &at][..]);
        rig.serve("/a", b"named");
        assert_eq!(named(&[fetch]), [at.as_str()]);
        rig.run(&[fetch]).unwrap();
        rig.serve("/a.zip", &zip(&[("luma/plugins/b.3gx", b"b"), (&at[1..], b"asked")]));
        // Not even the folder's name speaks for it.
        for (to, is_yes) in [("/luma/plugins", false), ("/luma/plugins/", true)] {
            let into = ["file", "/a.zip", "input", "^luma/plugins", "output", to];
            let steps = [ARCHIVE, extract(&into), DELETE_ARCHIVE];
            assert!(named(&steps).is_empty());
            let end = if is_yes { Ok(()) } else { Err(Fault::cancelled()) };
            assert_eq!(asked(&rig, &steps, is_yes), (guarded(&[&at]), end));
            assert_eq!(rig.card().len(), if is_yes { 2 } else { 1 });
        }
        let gone = ("rmdir", &["directory", "/luma/plugins"][..]);
        rig.put("luma/plugins/mine.3gx", "mine");
        let follow = rig.start(order("Sample", "a", &[gone]));
        assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/luma/plugins"])));
        assert_eq!(answer(&follow, false), guarded(&[&at]));
        assert_eq!((rig.end(&follow), rig.card().len()), (Err(Fault::cancelled()), 3));
        let moved = ("move", &["old", "/luma/plugins", "new", "/kept"][..]);
        assert_eq!(asked(&rig, &[moved], true), (guarded(&[&at]), Ok(())));
    }
}
