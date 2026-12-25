//! Add-ons are ticks beside the one script that installs the app.

use ui::model::PICK_KEY;

use super::every::{BOTH, THREE, put, stood, trio};
use super::*;
use crate::nav::store::orders::add_on;

const THEMES: &str = "/3ds/lantern/themes.bin";
const MUSIC: &str = "/3ds/lantern/music.bin";
const BODIES: [(&str, &[u8]); 3] = [("lantern.3dsx", b"new"), ("themes.bin", b"themes"), ("music.bin", b"music")];

/// Lantern with two add-ons, each one file.
fn with_add_ons() -> Made {
    let themes = script("[Add-on] Themes", &[download("themes.bin", THEMES)]);
    lantern(&format!("{themes}{}", script("[OPTIONAL] Music", &[download("music.bin", MUSIC)])))
}

/// Each row's label, whether it is one of several, and whether it is on.
fn rows(sheet: &Prompt) -> Vec<(&str, bool, bool)> {
    sheet.choices.iter().map(|row| (row.label.as_str(), row.key == Some(PICK_KEY), row.is_on)).collect()
}

/// The scripts of every run so far.
fn ran(bench: &Bench) -> Vec<String> {
    bench.app.store_runs().iter().map(|run| run.script.clone()).collect()
}

#[test]
fn a_tag_in_any_case_makes_an_add_on() {
    assert_eq!(add_on("[Add-on] Extra Music"), Some("Extra Music"));
    assert_eq!(add_on(" [ASSETS]Game data"), Some("Game data"));
    assert_eq!(add_on("[extra]"), Some("[extra]"), "a bare tag stays its name");
    assert_eq!([add_on("Lantern [Add-on]"), add_on("[git] Lantern"), add_on("[Ä")], [None; 3]);
}

#[test]
fn add_ons_are_ticked_beside_the_apps_script_and_run_after_it() {
    let mut bench = placed("store-add-ons", &[with_add_ons()], &BODIES);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!(rows(&sheet), [("lantern.3dsx", true, true), ("Themes", false, false), ("Music", false, false)]);
    assert_eq!(lines(&sheet), ["Writes lantern.3dsx", "Downloads from example.com"]);
    bench.press(Key::Down);
    let moved = prompt(&mut bench);
    assert_eq!((moved.cursor, rows(&moved)), (1, rows(&sheet)), "the pad alone chooses nothing");
    bench.press(Key::A);
    bench.tap(Touch::Row(2));
    let both = prompt(&mut bench);
    assert_eq!(rows(&both).iter().map(|row| row.2).collect::<Vec<_>>(), [true; 3]);
    let facts = every_fact(&mut bench);
    for path in [LANTERN, THEMES, MUSIC] {
        assert!(facts.iter().any(|(_, value)| value == path), "{path}: {facts:?}");
    }
    assert!(facts.iter().any(|(_, value)| value == "[Add-on] Themes"), "{facts:?}");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(ran(&bench), ["lantern.3dsx", "[Add-on] Themes", "[OPTIONAL] Music"]);
    assert_eq!(on_card(&bench, MUSIC).as_deref(), Some(&b"music"[..]));
    assert!(bench.app.store_runs().iter().all(|run| bench.nav.store.work.is_plain(run)));
}

#[test]
fn an_installed_app_takes_add_ons_alone() {
    let mut bench = placed("store-add-ons-alone", &[with_add_ons()], &BODIES);
    run(&mut bench, "Install");
    finish(&mut bench);
    option(&mut bench, "Install again");
    let sheet = prompt(&mut bench);
    assert_eq!(rows(&sheet)[..2], [("lantern.3dsx", true, true), ("Add-ons only", true, false)]);
    bench.tap(Touch::Row(1));
    let none = prompt(&mut bench);
    assert_eq!((rows(&none)[0].2, none.confirm.is_none()), (false, true), "nothing is left to install");
    bench.tap(Touch::Row(3));
    let alone = prompt(&mut bench);
    assert_eq!((alone.title.as_str(), alone.name.as_str()), ("Install add-ons?", "Lantern Sync"));
    assert_eq!(lines(&alone)[0], "Writes music.bin");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(ran(&bench).last().map(String::as_str), Some("[OPTIONAL] Music"));
    assert_eq!(bench.app.state.finished_installs().len(), 2);
    assert_eq!(standing(&mut bench), Standing::Installed, "an add-on says nothing of the app");
}

#[test]
fn a_refused_add_on_cannot_be_ticked_and_says_why_above() {
    let refused = script("[Extra] Archive", &[step("downloadRom", &["file", "a"])]);
    let mut bench = placed("store-add-on-refused", &[lantern(&refused)], &BODIES);
    option(&mut bench, "Install");
    prompt(&mut bench);
    bench.tap(Touch::Row(1));
    let sheet = prompt(&mut bench);
    assert_eq!(rows(&sheet), [("lantern.3dsx", true, true), ("Archive", false, false)]);
    assert!(sheet.confirm.is_some(), "the app itself still installs");
    let facts = every_fact(&mut bench);
    assert!(facts.iter().any(|(_, value)| value.starts_with("Install step not supported")), "{facts:?}");
}

#[test]
fn an_add_on_leaves_update_all_no_choice() {
    let own = [script("a", &[download("three", THREE)]), script("[Add-on] b", &[download("two", THREE)])].concat();
    let mut bench = stood("store-every-add-on", &trio(outdated("Cedar Three", THREE, own)), &BOTH);
    put(&mut bench, &[THREE]);
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
}
