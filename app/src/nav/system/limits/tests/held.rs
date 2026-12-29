//! Installer slot exclusion and closing guards for wrapper offload.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use server::failure::{Failure, Fault};
use server::lock::LockExt;
use server::state::{Finished, Job, Kind, Reach, Subject, Transfer};
use server::toast::Toast;
use ui::model::{Bottom, Key};

use super::super::offload::{OffloadOutcome, run_with_installer_hold};

use super::offload::{SAFE_ID_A, SNES_ROM, rom_icon};
use super::open_limits;
use super::plat::live_bench;
use crate::language;
use crate::tests::{is_silent, package, wait_until};
use crate::whole::FsExt;

#[test]
fn installs_sent_during_offload_wait_and_run_after_it() {
    let (mut bench, plat) = live_bench("limits_offload_held");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    let mut game = package();
    game[0x21CC..0x21D4].copy_from_slice(&0x0004_0000_0077_7700u64.to_be_bytes());
    bench.app.sd.write_all("/game.cia", &game).unwrap();
    open_limits(&mut bench);
    bench.screens();

    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let paused = bench.fake.pause.hold();
    bench.press(Key::Y);

    let is_offloading = |list: &[Arc<Transfer>]| list.iter().any(|it| it.job().kind == Kind::Uninstall);
    wait_until(|| bench.app.state.with_transfers(is_offloading), "offload never began");
    wait_until(|| bench.fake.pause.is_reached(), "offload reached delete_title");

    // Installer slot stays held while offload deletes the wrapper.
    let installer = bench.app.installer().unwrap();
    assert!(installer.hold().is_none(), "offload holds the install slot");
    installer.install_file("/game.cia", "game.cia", false).unwrap();
    assert!(installer.has_card("/game.cia"));
    let (_hold, quiet) = mpsc::channel::<()>();
    assert!(is_silent(&quiet));
    assert!(bench.app.state.finished_installs().is_empty() && bench.fake.host.installed.locked().is_empty());

    // Releasing offload lets the queued CIA install finish afterward.
    drop(paused);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "offload finished",
    );
    wait_until(|| bench.app.state.finished_installs().len() == 1, "the file install never ended");
    let ended = bench.app.state.finished();
    let is_offload = |done: &Finished| matches!(done, Finished::Job(job) if job.job.kind == Kind::Uninstall);
    let (offload, install) =
        (ended.iter().position(is_offload), ended.iter().position(|done| matches!(done, Finished::Install(_))));
    assert!(offload.is_some() && offload < install, "{ended:?}");
    assert_eq!(*bench.fake.deleted.locked(), [SAFE_ID_A]);
    assert_eq!(*bench.fake.host.installed.locked(), game);
}

#[test]
fn offload_fails_with_already_running_while_installer_holds_slot() {
    let (mut bench, plat) = live_bench("limits_offload_slot_busy");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);
    bench.screens();

    let installer = bench.app.installer().unwrap();
    let _held = installer.hold().expect("install slot should be free");
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.press(Key::Y);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "refused offload harvested",
    );

    assert!(bench.fake.deleted.locked().is_empty(), "delete_title must not run while slot held");
    let raised = bench.app.refusals.take_toast().expect("AlreadyRunning toast");
    assert_eq!(raised.toast, Toast::NotStarted);
    assert!(
        raised.values[0].eq_ignore_ascii_case(&language::cause(&Failure::AlreadyRunning.into())),
        "{:?}",
        raised.values
    );
    assert!(bench.app.emu_prefs.current().game(SNES_ROM).is_none());
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected detail menu") };
    assert!(menu.rows.rows.iter().any(|row| row.name == "Pixel Quest"));
}

#[test]
fn offload_fails_with_sweep_running_when_ticket_sweep_holds_slot() {
    let (mut bench, plat) = live_bench("limits_offload_sweep_busy");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);
    bench.screens();

    let installer = bench.app.installer().unwrap();
    let _held = installer.hold().expect("install slot should be free");
    let _sweep = bench.app.state.begin(Job::new(Kind::Delete, Subject::UnusedTickets), 1, Reach::Anywhere);
    assert!(bench.app.state.is_removing_tickets());

    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.press(Key::Y);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "sweep-refused offload harvested",
    );

    assert!(bench.fake.deleted.locked().is_empty(), "delete_title must not run during sweep");
    let raised = bench.app.refusals.take_toast().expect("SweepRunning toast");
    assert_eq!(raised.toast, Toast::NotStarted);
    assert!(
        raised.values[0].eq_ignore_ascii_case(&language::cause(&Failure::SweepRunning.into())),
        "{:?}",
        raised.values
    );
}

#[test]
fn offload_returns_cleanly_while_closing_without_deleting_or_toasting() {
    let (mut bench, plat) = live_bench("limits_offload_closing");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);
    bench.screens();

    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    assert!(bench.app.state.begin_closing());
    bench.press(Key::Y);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "closing offload finished",
    );

    assert!(bench.fake.deleted.locked().is_empty(), "closing offload must not delete");
    assert!(bench.app.refusals.take_toast().is_none(), "closing offload must not raise toast");
}

#[test]
fn opener_errors_and_mid_open_closing_are_handled_without_running_work() {
    let (bench, _) = live_bench("limits_offload_open_err");
    let ran = AtomicBool::new(false);
    let err = Failure::NoThread.io(io::ErrorKind::Other);
    let expected = Fault::of_io(&err);
    let outcome = run_with_installer_hold(
        &bench.app.state,
        || Err(err),
        || {
            ran.store(true, Ordering::Relaxed);
            OffloadOutcome { result: Ok(()), removed: None }
        },
    );
    assert!(!ran.load(Ordering::Relaxed));
    assert_eq!(outcome.result, Err(expected));
    assert_eq!(outcome.removed, None);

    // Closing during open skips hold and returns cleanly.
    let state = bench.app.state.clone();
    let installer = bench.app.installer().unwrap();
    let mid_close = run_with_installer_hold(
        &bench.app.state,
        move || {
            state.begin_closing();
            Ok(installer)
        },
        || {
            ran.store(true, Ordering::Relaxed);
            OffloadOutcome { result: Ok(()), removed: None }
        },
    );
    assert!(!ran.load(Ordering::Relaxed));
    assert_eq!(mid_close.result, Ok(()));
    assert_eq!(mid_close.removed, None);

    // An open error while already closing also returns cleanly.
    let state = bench.app.state.clone();
    state.reopen();
    let err_on_close = run_with_installer_hold(
        &bench.app.state,
        move || {
            state.begin_closing();
            Err(io::Error::other("late open error"))
        },
        || {
            ran.store(true, Ordering::Relaxed);
            OffloadOutcome { result: Ok(()), removed: None }
        },
    );
    assert!(!ran.load(Ordering::Relaxed));
    assert_eq!(err_on_close.result, Ok(()));
    assert_eq!(err_on_close.removed, None);
}
