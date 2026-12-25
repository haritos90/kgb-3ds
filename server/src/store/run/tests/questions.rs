//! What a question shows, and how long its answer holds.

use super::*;
use crate::store::follow::MOST_LISTED;
use crate::store::tests::question;

const MAKE: (&str, &[&str]) = ("mkdir", &["directory", "/junk"]);
const REMOVE: (&str, &[&str]) = ("rmdir", &["directory", "/junk"]);
const FILL: (&str, &[&str]) = ("move", &["old", "/roms", "new", "/junk"]);

#[test]
fn an_answer_about_a_folder_holds_for_what_was_in_it() {
    let rig = rig("filled-again");
    rig.put("junk/a", "old");
    rig.put("roms/a.sfc", "my game");
    let follow = rig.start(order("Sample", "a", &[MAKE, REMOVE, FILL, REMOVE]));
    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/junk"])));
    assert_eq!(answer(&follow, false), Ask::Remove(listed(&["/junk"])));
    assert_eq!((rig.end(&follow), rig.card()), (Ok(()), vec!["junk/a.sfc=my game".into()]));
}

#[test]
fn a_folder_filled_after_its_answer_is_asked_about_again() {
    let rig = rig("filled-between");
    rig.put("roms/a.sfc", "my game");
    rig.put("old/a", "old");
    let old: (&str, &[&str]) = ("rmdir", &["directory", "/old"]);
    let inside: (&str, &[&str]) = ("move", &["old", "/roms/a.sfc", "new", "/junk/a.sfc"]);
    let follow = rig.start(order("Sample", "a", &[MAKE, old, inside, REMOVE]));
    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/old", "/junk"])));
    assert_eq!(answer(&follow, false), Ask::Remove(listed(&["/junk"])));
    assert_eq!((rig.end(&follow), rig.card()), (Ok(()), vec!["junk/a.sfc=my game".into(), "roms/".into()]));
}

#[test]
fn a_folder_an_upload_fills_again_is_asked_about_again() {
    let rig = rig("filled-by-others");
    rig.put("junk/a", "old");
    let pause = ("promptMessage", &["message", "Go on?", "count", "0"][..]);
    let follow = rig.start(order("Sample", "a", &[REMOVE, pause, REMOVE]));
    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/junk"])));
    let paused = question(&follow);
    rig.put("junk/a.sfc", "my game");
    assert!(follow.answer(paused.number, true));
    assert_eq!(answer(&follow, false), Ask::Remove(listed(&["/junk"])));
    assert_eq!((rig.end(&follow), rig.card()), (Ok(()), vec!["junk/a.sfc=my game".into()]));
}

#[test]
fn a_question_and_its_row_show_plain_letters() {
    let rig = rig("plain-letters");
    rig.serve("/a.3dsx", b"program");
    let ask = ("promptMessage", &["message", "Go on?\n\n\n\nPress A.\u{202e}\u{1b}\0", "count", "0"][..]);
    let follow = rig.start(order("Sample\n\u{202e}", "a\u{7}\nb", &[ask, DOWNLOAD]));
    assert_eq!((follow.app.as_str(), follow.script.as_str()), ("Sample", "a b"));
    assert_eq!(answer(&follow, true), Ask::Store { text: "Go on?\nPress A.".into(), name: None });
    rig.end(&follow).unwrap();
    assert_eq!(rig.state.finished_installs().pop().unwrap().name, "Sample");
    let run = &rig.store.noted().unwrap().installed[0];
    assert_eq!((run.app.as_str(), run.script.as_str()), ("Sample", "a b"));
}

#[test]
fn a_long_list_shows_its_first_paths_and_a_count() {
    let rig = rig("long-list");
    let names: Vec<String> = (0..MOST_LISTED).map(|at| format!("luma/{}/{at:03}", "x".repeat(200))).collect();
    let mut members: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
    members.push(("boot.firm", b"other"));
    rig.serve("/a.zip", &zip(&members));
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/"]);
    let follow = rig.start(order("Sample", "a", &[ARCHIVE, unpack, DELETE_ARCHIVE]));
    let (first, second) = (question(&follow), question(&follow));
    assert!(Arc::ptr_eq(&first.ask, &second.ask), "a look copies no path");
    let Ask::Guarded(shown) = first.ask.as_ref() else { panic!("{first:?}") };
    assert_eq!((shown.first.len(), shown.count), (MOST_LISTED, MOST_LISTED + 1));
    // No long list pushes a start-up program out of sight.
    assert_eq!(shown.first[..2], ["/boot.firm".to_string(), format!("/{}", names[0])]);
    assert!(follow.answer(first.number, false));
    assert_eq!((rig.end(&follow), rig.card().len()), (Err(Fault::cancelled()), 0));
}
