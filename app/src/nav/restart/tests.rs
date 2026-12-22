//! Closing NAND never waits for a restart.

use std::time::Instant;

use server::lock::LockExt;
use server::state::{Active, Job, Kind, Subject};
use ui::lang::Language;

use super::*;
use crate::buttons::Buttons;
use crate::nav::Keys;
use crate::nav::code::tests::serving;
use crate::period::CONFIRM_GUARD;
use crate::remote::Source;
use crate::tests::{Bench, answered};

fn open() -> Settings {
    Settings { is_debug: true, is_nand_on: true, ..answered() }
}

fn closed() -> Settings {
    Settings { is_nand_on: false, ..open() }
}

/// A bench whose server runs with NAND unlocked.
fn served(name: &str) -> Bench {
    let (mut bench, _) = serving(name, &open());
    (bench.app.served_settings, bench.app.should_serve) = (Some(open()), true);
    bench.app.state.unlock_nand(Instant::now());
    assert!(bench.app.state.is_nand_unlocked(Instant::now()));
    bench
}

/// A client's download of `path`, begun and not ended.
fn download(bench: &Bench, path: &str) -> Active {
    let job = Job::new(Kind::Download, Subject::Path(path.into()));
    bench.app.state.begin_from([192, 168, 1, 66].into(), job, 1 << 30, 0)
}

/// Settings makes `edited` of what it shows.
fn edit(bench: &mut Bench, edited: &Settings) {
    bench.nav.apply_edited(&mut bench.app, Some(edited));
    bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
}

fn is_asking(bench: &Bench) -> bool {
    matches!(bench.nav.ask, Some(Ask::Restart(_)))
}

/// Whether NAND is open anywhere: files, PIN, keys.
fn is_open(bench: &Bench) -> bool {
    let (app, now) = (&bench.app, Instant::now());
    let pin = app.state.nand_pin(now, |bytes| app.plat.secret(bytes)).unwrap();
    app.storages.has_nand()
        || app.state.settings().has_nand_access()
        || app.state.is_nand_unlocked(now)
        || pin.is_some()
}

fn has_restarted(bench: &Bench) -> bool {
    bench.app.server.is_none()
}

#[test]
fn nand_access_or_debug_options_off_close_nand_at_once_and_the_restart_waits() {
    for off in [closed(), Settings { is_debug: false, ..open() }] {
        let mut bench = served("restart-close");
        let (inside, card) = (download(&bench, "/!ctrnand/a.bin"), download(&bench, "/a.bin"));
        assert!(is_open(&bench));
        edit(&mut bench, &off);
        assert!(is_asking(&bench) && !is_open(&bench), "closed before any answer");
        assert!(inside.transfer.is_cancelled() && !card.transfer.is_cancelled());
        drop(inside);
        bench.press(Key::Y);
        bench.app.tick(true);
        assert!(bench.app.restart_waits() && !has_restarted(&bench), "the card's download goes on");
        drop(card);
        bench.app.tick(true);
        assert!(has_restarted(&bench) && !bench.app.restart_waits() && !is_open(&bench));
        assert_eq!(bench.app.state.settings(), off);
    }
}

#[test]
fn x_restarts_at_once_whatever_runs() {
    let mut bench = served("restart-now");
    let _card = download(&bench, "/a.bin");
    edit(&mut bench, &closed());
    bench.press(Key::X);
    assert!(has_restarted(&bench) && !is_open(&bench));
}

#[test]
fn b_takes_the_change_back_and_leaves_nothing_signed_in_or_unlocked() {
    let mut bench = served("restart-back");
    let pin = |bench: &Bench| bench.app.state.nand_pin(Instant::now(), |bytes| bench.app.plat.secret(bytes)).unwrap();
    bench.fake.secret_offers.locked().extend([246_810, 975_313]);
    assert_eq!(pin(&bench).unwrap().pin.to_string(), "246810");
    edit(&mut bench, &Settings { is_debug: false, port: 8080, ..open() });
    let Some(Ask::Restart(restart)) = &bench.nav.ask else { panic!("no question") };
    let named = [Label::SettingPort, Label::SettingNandAccess, Label::SettingDebugOptions].map(language::text);
    assert_eq!(restart.prompt().name, screens::listed(&named, Language::DEFAULT.locale()));
    bench.press(Key::B);
    assert_eq!(bench.app.state.settings(), open());
    assert!(bench.nav.ask.is_none() && !bench.app.restart_waits() && !has_restarted(&bench));
    assert!(!bench.app.state.is_nand_unlocked(Instant::now()), "asks for keys again");
    assert_eq!(pin(&bench).unwrap().pin.to_string(), "975313");
}

#[test]
fn only_a_later_press_at_the_console_opens_nand_again() {
    let from_page = |bench: &mut Bench| {
        let bit = Buttons::from(Key::B);
        bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
    };
    let mut bench = served("restart-back-page");
    edit(&mut bench, &closed());
    from_page(&mut bench);
    assert!(is_asking(&bench) && !is_open(&bench), "a page opens nothing");
    bench.nav.ask_since = Instant::now();
    bench.press(Key::B);
    assert!(is_asking(&bench) && !is_open(&bench), "the press that left Settings");
    bench.nav.ask_since -= CONFIRM_GUARD;
    bench.press(Key::B);
    assert!(!is_asking(&bench) && is_open(&bench));
    edit(&mut bench, &Settings { port: 8080, ..open() });
    from_page(&mut bench);
    assert!(!is_asking(&bench) && is_open(&bench), "B only closes this one");
}

#[test]
fn a_restart_already_waiting_opens_nand_no_more() {
    let mut bench = served("restart-waiting");
    let card = download(&bench, "/a.bin");
    edit(&mut bench, &Settings { port: 8080, ..open() });
    bench.press(Key::Y);
    edit(&mut bench, &Settings { port: 8080, ..closed() });
    assert!(is_asking(&bench) && !is_open(&bench));
    drop(card);
    // Unanswered, the restart that waited goes ahead.
    bench.app.tick(true);
    assert!(has_restarted(&bench) && !is_open(&bench));
    assert_eq!(bench.app.state.settings().port, 8080);
}

#[test]
fn a_dropped_restart_leaves_nand_closed_and_is_not_asked_for_again() {
    let mut bench = served("restart-dropped");
    let _card = download(&bench, "/a.bin");
    edit(&mut bench, &closed());
    bench.press(Key::Y);
    bench.app.cancel_restart();
    edit(&mut bench, &Settings { has_autostart: false, ..closed() });
    assert!(!is_asking(&bench) && !bench.app.restart_waits() && !is_open(&bench));
    // The running server still serves NAND: nothing restarts.
    edit(&mut bench, &open());
    assert!(!is_asking(&bench) && !has_restarted(&bench) && bench.app.state.settings().has_nand_access());
}
