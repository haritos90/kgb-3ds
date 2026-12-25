//! What a removal names, takes and leaves.

use std::sync::atomic::{AtomicBool, Ordering};

use server::card::aside_path;
use server::state::Which;
use server::storage::STORE_FILE;

use super::*;
use crate::nav::store::work::Work;
use crate::tests::{SlowFs, wait_until};

/// A body that stops halfway, and its release.
pub fn paused(bytes: &[u8]) -> (Site, Arc<AtomicBool>) {
    let go = Arc::new(AtomicBool::new(false));
    (Site::Paused { bytes: bytes.to_vec(), at: 1, go: go.clone() }, go)
}

#[test]
fn a_cancelled_first_run_reads_as_not_installed_and_offers_remove() {
    let app = with_steps(&[download("late.bin", "/3ds/lantern/late.bin")]);
    let mut bench = placed("store-cancelled", &[app], &[("lantern.3dsx", b"new")]);
    let (site, go) = paused(b"slow bytes");
    bench.fake.host.sites.serve(&format!("{WEB}/late.bin"), site);
    run(&mut bench, "Install");
    wait_until(|| on_card(&bench, LANTERN).is_some(), "the first file");
    bench.press(Key::A);
    let shown = menu(&mut bench);
    let (name, value) = pairs(&shown)[1];
    assert!(name == "Install" && value.starts_with("Downloading"), "it runs already: {value}");
    bench.press(Key::B);
    bench.app.cancel(Which::Every, Source::Console);
    go.store(true, Ordering::Release);
    finish(&mut bench);
    assert!(on_card(&bench, LANTERN).is_some(), "it left its first file");
    assert_eq!(standing(&mut bench), Standing::Absent);
    assert_eq!(list(&mut bench).counts[1], 0);
    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.cancel.label.as_str()), ("Remove?", "Keep"));
    assert!(lines(&sheet).contains(&"Deletes lantern.3dsx"), "{sheet:?}");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN), None);
    bench.press(Key::A);
    assert!(pairs(&menu(&mut bench)).iter().all(|(name, _)| *name != "Remove"));
}

#[test]
fn removal_names_the_start_up_file_that_stays() {
    let app = with_steps(&[download("menu.3dsx", "/boot.3dsx")]);
    let mut bench = placed("store-stays", &[app], &[("lantern.3dsx", b"new"), ("menu.3dsx", b"menu")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert_eq!(lines(&sheet)[..3], ["Deletes lantern.3dsx", "Undo puts it back", "A start-up file stays: boot.3dsx"]);
    let facts = page(&mut bench);
    assert_eq!((value(&facts, "Deletes"), value(&facts, "Start-up file")), (Some(LANTERN), Some("/boot.3dsx")));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!((on_card(&bench, LANTERN), on_card(&bench, "/boot.3dsx").is_some()), (None, true));
}

#[test]
fn removal_names_the_changed_file_that_stays() {
    const SETTINGS: &str = "/3ds/lantern/lantern.ini";
    let app = with_steps(&[download("lantern.ini", SETTINGS)]);
    let mut bench = placed("store-changed", &[app], &[("lantern.3dsx", b"new"), ("lantern.ini", b"settings")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    bench.app.sd.write_all(SETTINGS, b"my settings").unwrap();
    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert_eq!(lines(&sheet)[..3], ["Deletes lantern.3dsx", "Undo puts it back", "A changed file stays: lantern.ini"]);
    assert_eq!(value(&page(&mut bench), "File"), Some(SETTINGS));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!((on_card(&bench, LANTERN), on_card(&bench, SETTINGS).is_some()), (None, true));
}

#[test]
fn removal_past_undo_says_so_and_b_keeps_the_app() {
    let mut bench = placed("store-no-undo", &[lantern("")], &[("lantern.3dsx", b"new")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.lines[1].text.as_str(), sheet.lines[1].tone), ("Undo cannot keep it: no way back", Tone::Bad));
    assert_eq!((sheet.confirm.unwrap().label.as_str(), sheet.is_dangerous), ("Delete", true));
    answer(&mut bench, Key::B);
    assert!(on_card(&bench, LANTERN).is_some());
    option(&mut bench, "Remove");
    prompt(&mut bench);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN), None);
}

#[test]
fn remove_is_offered_while_anything_of_the_app_is_left() {
    let app = with_steps(&[download("late.bin", "/3ds/lantern/late.bin")]);
    let mut bench = placed("store-leftovers", &[app], &[("lantern.3dsx", b"new"), ("late.bin", b"late")]);
    // The folder was there before, so no run made it.
    bench.app.sd.mkdirs("/3ds/lantern").unwrap();
    run(&mut bench, "Install");
    finish(&mut bench);
    for (path, is_offered) in [(LANTERN, true), ("/3ds/lantern/late.bin", false)] {
        bench.app.sd.remove_file(path).unwrap();
        // The next job's end brings another look at the note.
        bench.nav.store.work = Work::default();
        bench.nav.titles.reload_homebrew();
        settle(&mut bench);
        assert_eq!(standing(&mut bench), Standing::Absent);
        bench.press(Key::A);
        let is_there = pairs(&menu(&mut bench)).iter().any(|(name, _)| *name == "Remove");
        bench.press(Key::B);
        assert_eq!(is_there, is_offered, "{path}");
    }
}

#[test]
fn a_removal_that_cannot_read_the_note_says_so_and_deletes_nothing() {
    let card = SlowFs::new(crate::tests::card("store-remove-unread"));
    let mut bench = placed_over(card.clone(), &[lantern("")], &[("lantern.3dsx", b"new")], &unchecked());
    run(&mut bench, "Install");
    finish(&mut bench);
    option(&mut bench, "Remove");
    assert!(prompt(&mut bench).confirm.is_some());
    *card.broken.lock().unwrap() = Some(STORE_FILE);
    answer(&mut bench, Key::Y);
    let mut toast = None;
    let is_told = || {
        toast = bench.toast();
        toast.is_some()
    };
    wait_until(is_told, "a word on it");
    assert!(toast.as_deref().unwrap_or_default().starts_with("Not started: "), "{toast:?}");
    assert!(on_card(&bench, LANTERN).is_some());
}

#[test]
fn an_app_the_store_did_not_place_has_no_remove() {
    let mut bench = placed("store-foreign-app", &[lantern("")], &[]);
    bench.app.sd.mkdirs("/3ds/lantern").unwrap();
    bench.app.sd.write_all(LANTERN, b"mine").unwrap();
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    assert_ne!(standing(&mut bench), Standing::Absent);
    bench.press(Key::A);
    assert!(pairs(&menu(&mut bench)).iter().all(|(name, _)| *name != "Remove"));
}

#[test]
fn a_title_app_says_what_it_installs() {
    let mut anvil_package = package();
    anvil_package[TITLE_ID_AT..][..8].copy_from_slice(&ANVIL.to_be_bytes());
    let mut bench = placed("store-title", &[anvil()], &[("anvil.cia", &anvil_package)]);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!(lines(&sheet)[0], "Installs anvil.cia");
    assert!(sheet.picks()[0].is_on);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(bench.app.state.finished_installs()[0].failure, None);
    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert!(lines(&sheet).iter().any(|line| line.starts_with("Uninstall its title in")), "{sheet:?}");
    assert_eq!(sheet.confirm, None, "a title goes under Titles");
    assert_eq!(sheet.cancel.label, "Back", "nothing here is kept or removed");
}

#[test]
fn a_note_left_aside_by_a_power_cut_still_offers_remove() {
    let mut bench = placed("store-note-aside", &[lantern("")], &[("lantern.3dsx", b"new")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    bench.app.sd.rename(STORE_FILE, &aside_path(STORE_FILE)).unwrap();
    // A new launch reads the note for the first time.
    bench.nav.store = super::super::super::State::new();
    let mut bench = opened(bench);
    settle(&mut bench);
    bench.press(Key::A);
    assert!(pairs(&menu(&mut bench)).iter().any(|(name, _)| *name == "Remove"));
}

#[test]
fn a_removal_that_only_leaves_a_file_has_nothing_to_confirm() {
    let app = with_steps(&[download("menu.3dsx", "/boot.3dsx")]);
    let mut bench = placed("store-only-stays", &[app], &[("lantern.3dsx", b"new"), ("menu.3dsx", b"menu")]);
    // The folder was there before, so no run made it.
    bench.app.sd.mkdirs("/3ds/lantern").unwrap();
    run(&mut bench, "Install");
    finish(&mut bench);
    bench.app.sd.remove_file(LANTERN).unwrap();
    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert_eq!(lines(&sheet), ["A start-up file stays: boot.3dsx"]);
    assert_eq!((sheet.confirm.as_ref(), sheet.cancel.label.as_str()), (None, "Back"));
}
