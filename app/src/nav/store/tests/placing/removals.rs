//! What a removal names, takes and leaves.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::card::{aside_path, dirs};
use server::state::Which;
use server::storage::STORE_FILE;
use server::time::Formats;

use super::*;
use crate::app::App;
use crate::nav::Nav;
use crate::tests::{GuardedFs, card, trusted};
use crate::view::View;

/// A body that stops halfway, and its release.
fn paused(bytes: &[u8]) -> (Site, Arc<AtomicBool>) {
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
    bench.press(Key::X);
    assert_eq!(pairs(&menu(&mut bench))[0], ("Install", "Queued"), "a second run waits");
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
    bench.press(Key::X);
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
    assert_eq!(lines(&sheet)[..3], ["Deletes lantern.3dsx", "Undo puts them back", "A start-up file stays: boot.3dsx"]);
    let facts = page(&mut bench);
    assert_eq!((value(&facts, "Deletes"), value(&facts, "Start-up file")), (Some(LANTERN), Some("/boot.3dsx")));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!((on_card(&bench, LANTERN), on_card(&bench, "/boot.3dsx").is_some()), (None, true));
}

#[test]
fn removal_past_undo_says_so_and_b_keeps_the_app() {
    let mut bench = placed("store-no-undo", &[lantern("")], &[("lantern.3dsx", b"new")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.lines[1].text.as_str(), sheet.lines[1].tone), ("Undo cannot keep them: no way back", Tone::Bad));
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
fn an_app_the_store_did_not_place_has_no_remove() {
    let mut bench = placed("store-foreign-app", &[lantern("")], &[]);
    bench.app.sd.mkdirs("/3ds/lantern").unwrap();
    bench.app.sd.write_all(LANTERN, b"mine").unwrap();
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    assert_ne!(standing(&mut bench), Standing::Absent);
    bench.press(Key::X);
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

/// Screens again until `is_ready`, as frames go by.
fn frames_until(bench: &mut Bench, what: &str, is_ready: impl Fn(&mut Bench) -> bool) {
    wait_until(
        || {
            bench.app.tick_homebrew(false, Instant::now());
            bench.nav.tick(&bench.app, true);
            is_ready(bench)
        },
        what,
    );
}

/// The open sheet once its facts were read.
fn read_sheet(bench: &mut Bench) {
    let is_read = |bench: &mut Bench| asked(bench).is_some_and(|sheet| sheet.confirm.is_some());
    frames_until(bench, "the sheet's facts", is_read);
}

#[test]
fn an_install_and_a_removal_touch_no_card_on_the_screen_thread() {
    let made = lantern("");
    let site = site_of(std::slice::from_ref(&made));
    let sd = card("store-guarded-card");
    sd.mkdirs(dirs::APP).unwrap();
    unchecked().save(sd.as_ref(), Formats::default()).unwrap();
    sd.write_all(RELEASES_FILE, site.0.as_bytes()).unwrap();
    let fake = Arc::new(Fake::installed(OWN, site.1));
    fake.all_workers_apart.store(true, Ordering::Relaxed);
    let answer_of = Site::Body { bytes: b"new".to_vec(), length: Some(3) };
    fake.host.sites.serve(&format!("{WEB}/lantern.3dsx"), answer_of);
    let app = App::trusting(fake.clone(), GuardedFs::wrapping(sd.clone(), fake.guard.clone()), trusted());
    app.state.show_screens(true);
    let mut bench = Bench { view: View::new(app.plat.as_ref()), nav: Nav::starting(&app), app, fake };
    bench.read_titles(&[]);
    bench.tap(Touch::Tab(Tab::Store));
    bench.fake.guard.arm();
    let has_row = |bench: &mut Bench| matches!(bench.screens().0.body, Top::Store(list) if list.rows.total == 1);
    frames_until(&mut bench, "the table", has_row);
    option(&mut bench, "Install");
    read_sheet(&mut bench);
    answer(&mut bench, Key::Y);
    let is_here = |bench: &mut Bench| {
        bench.press(Key::X);
        let has_remove = pairs(&menu(bench)).iter().any(|(name, _)| *name == "Remove");
        bench.press(Key::B);
        has_remove
    };
    frames_until(&mut bench, "the note", is_here);
    option(&mut bench, "Remove");
    read_sheet(&mut bench);
    answer(&mut bench, Key::Y);
    frames_until(&mut bench, "the removal", |_| sd.stat(LANTERN).is_err());
    bench.fake.guard.disarm();
    wait_until(|| !bench.app.is_settling(), "the app's rest");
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
    bench.press(Key::X);
    assert!(pairs(&menu(&mut bench)).iter().any(|(name, _)| *name == "Remove"));
}
