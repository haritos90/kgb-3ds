//! Mutual exclusion between retro wrapper installs and `Installer`.

use std::io;
use std::sync::atomic::Ordering;

use server::emu::GlobalDefault;
use server::emu::prefs::Prefs;
use server::failure::{Failure, Fault};
use server::lock::LockExt;
use server::platform::{InstallMode, Titles};
use server::state::{Finished, Job, JobEnd, Kind, Note, Reach, Subject};
use server::wrap::is_safe_title_id;

use super::fixtures::{seed_kct, seed_sd_titles};
use super::support::CertPlat;
use super::{DEST_ROM, DOWNLOAD_ROM, open_folder, put};
use crate::language;
use crate::nav::files::actions::Action;
use crate::nav::tests::choose;
use crate::tests::{Bench, package, wait_until};
use crate::whole::FsExt;

const CIA_ID: u64 = 0x0004_0000_0077_7700;

fn has_note(bench: &Bench, expected: &Note) -> bool {
    bench.app.state.with_log_since(0, |mut since| since.lines.any(|line| line.note == *expected))
}

#[test]
fn installer_cia_job_waits_while_retro_wrapper_install_is_in_flight() {
    let (mut bench, hooks) = CertPlat::bench_with_hooks("retro-held-wait", true, true);
    bench.app.should_serve = false;
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-HELD-WAIT");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &[]);

    let mut game = package();
    game[0x21CC..0x21D4].copy_from_slice(&CIA_ID.to_be_bytes());
    bench.app.sd.write_all("/game.cia", &game).unwrap();

    open_folder(&mut bench, "/downloads");
    hooks.cert_gate.close();
    hooks.recheck_gate.close();

    choose(&mut bench, "Starlight.gbc", Action::Install);
    wait_until(|| hooks.cert_gate.calls() == 1, "wrapper install paused at cert gate");

    let installer = bench.app.installer().unwrap();
    assert!(installer.hold().is_none(), "wrapper install holds the queue");

    // Queued CIA waits until the wrapper drops the slot.
    installer.install_file("/game.cia", "game.cia", false).unwrap();
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert!(bench.fake.host.installed.locked().is_empty());
    assert!(bench.app.state.finished_installs().is_empty());

    hooks.cert_gate.release();
    wait_until(|| hooks.recheck_gate.calls() == 1, "wrapper installed, still holding slot");
    assert_eq!(bench.fake.host.install_modes.locked().len(), 1);
    assert!(installer.hold().is_none(), "slot stays held across wrapper work");
    assert!(bench.app.state.finished_installs().is_empty());

    hooks.recheck_gate.release();
    wait_until(|| !bench.app.is_settling(), "wrapper install settled");
    wait_until(|| bench.app.state.finished_installs().len() == 1, "queued CIA install ended");

    let titles = bench.fake.host.titles(false).unwrap();
    assert_eq!(titles.len(), 2);
    assert!(titles.iter().any(|title| title.id == CIA_ID));
    assert!(titles.iter().any(|title| is_safe_title_id(title.id)));
    assert_eq!(bench.fake.host.install_modes.locked().len(), 2);

    let ended = bench.app.state.finished();
    let is_wrapper = |done: &Finished| matches!(done, Finished::Job(job) if job.job.kind == Kind::Install && job.end == JobEnd::Done);
    let (wrapper_pos, cia_pos) =
        (ended.iter().position(is_wrapper), ended.iter().position(|done| matches!(done, Finished::Install(_))));
    assert!(wrapper_pos.is_some() && wrapper_pos < cia_pos, "{ended:?}");

    wait_until(|| installer.is_idle(), "installer became idle");
    assert!(installer.hold().is_some(), "slot free after both installs");
}

#[test]
fn held_installer_refuses_wrapper_with_already_running_and_allows_folder_copy() {
    let (mut bench, rechecks) = CertPlat::bench("retro-held-refuse", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-HELD-WRAP");
    put(bench.app.sd.as_ref(), "/downloads/Harbor.gbc", b"GBC-FOLDER-HELD");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    let installer = bench.app.installer().unwrap();
    let held = installer.hold().expect("slot free");

    // Copy succeeds, wrapper build refuses without calling begin_install.
    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-HELD-WRAP");
    assert!(bench.fake.host.install_modes.locked().is_empty(), "must not invoke begin_install");
    assert!(bench.fake.host.titles(false).unwrap().is_empty());
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    assert!(!bench.app.retro_install_busy.load(Ordering::Acquire));
    let toast = bench.app.refusals.take_toast().expect("AlreadyRunning toast");
    assert!(
        toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::AlreadyRunning.into())),
        "{:?}",
        toast.values
    );
    assert!(has_note(&bench, &Note::install_refused("Starlight", Failure::AlreadyRunning)));

    // In-folder wrapper also refuses while slot is held.
    open_folder(&mut bench, "/roms/gb");
    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    let toast2 = bench.app.refusals.take_toast().expect("AlreadyRunning toast");
    assert!(
        toast2.values[0].eq_ignore_ascii_case(&language::cause(&Failure::AlreadyRunning.into())),
        "{:?}",
        toast2.values
    );

    // Plain RetroArch folder copy never acquires the installer slot.
    let mut folder_prefs = Prefs::default();
    folder_prefs.global = GlobalDefault::RomFolder;
    bench.app.emu_prefs.apply(&bench.app, folder_prefs);
    open_folder(&mut bench, "/downloads");
    choose(&mut bench, "Harbor.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all("/roms/gb/Harbor.gbc").unwrap(), b"GBC-FOLDER-HELD");
    assert!(bench.app.refusals.take_toast().is_none(), "plain folder copy stays unaffected");
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert_eq!(rechecks.load(Ordering::Acquire), 2);
    assert!(!bench.app.retro_install_busy.load(Ordering::Acquire));

    // Dropping the hold lets the wrapper install succeed.
    drop(held);
    let mut home_prefs = Prefs::default();
    home_prefs.global = GlobalDefault::HomeIcon;
    bench.app.emu_prefs.apply(&bench.app, home_prefs);
    open_folder(&mut bench, "/roms/gb");
    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace]);
    assert!(bench.app.refusals.take_toast().is_none());
    let titles = bench.fake.host.titles(false).unwrap();
    assert_eq!(titles.len(), 1);
    assert!(is_safe_title_id(titles[0].id));
}

#[test]
fn held_installer_during_ticket_sweep_refuses_wrapper_with_sweep_running() {
    let (mut bench, rechecks) = CertPlat::bench("retro-held-sweep", true, true);
    put(bench.app.sd.as_ref(), DEST_ROM, b"GBC-SWEEP");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &[]);
    open_folder(&mut bench, "/roms/gb");

    let installer = bench.app.installer().unwrap();
    let _held = installer.hold().expect("slot free");
    let sweep_job = Job::new(Kind::Delete, Subject::UnusedTickets);
    let _sweep = bench.app.state.begin(sweep_job, 0, Reach::Anywhere);
    assert!(bench.app.state.is_removing_tickets());

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert!(bench.fake.host.install_modes.locked().is_empty(), "must not invoke begin_install");
    assert!(bench.fake.host.titles(false).unwrap().is_empty());
    assert_eq!(rechecks.load(Ordering::Acquire), 0);
    assert!(!bench.app.retro_install_busy.load(Ordering::Acquire));
    let toast = bench.app.refusals.take_toast().expect("SweepRunning toast");
    assert!(
        toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::SweepRunning.into())),
        "{:?}",
        toast.values
    );
    assert!(has_note(&bench, &Note::install_refused("Starlight", Failure::SweepRunning)));
}

#[test]
fn open_wrapper_installer_surfaces_io_fault_and_stays_quiet_when_closing() {
    let (mut bench, rechecks) = CertPlat::bench("retro-open-installer-fault", true, true);
    let err = io::Error::new(io::ErrorKind::PermissionDenied, "denied");
    let expected = Fault::of_io(&err);

    let opened = super::super::open_wrapper_installer(
        bench.app.plat.as_ref(),
        &bench.app.state,
        &bench.app.refusals,
        "Starlight",
        true,
        || Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
    );
    assert!(opened.is_none());
    let toast = bench.app.refusals.take_toast().expect("AccessDenied toast");
    assert!(
        toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::AccessDenied.into())),
        "{:?}",
        toast.values
    );
    assert!(has_note(&bench, &Note::install_refused("Starlight", expected)));
    assert_eq!(rechecks.load(Ordering::Acquire), 1);

    // Closing mid-open discards the opened installer without a refusal.
    let state = bench.app.state.clone();
    let installer = bench.app.installer().unwrap();
    let mid_close = super::super::open_wrapper_installer(
        bench.app.plat.as_ref(),
        &bench.app.state,
        &bench.app.refusals,
        "Harbor",
        true,
        move || {
            state.begin_closing();
            Ok(installer)
        },
    );
    assert!(mid_close.is_none());
    assert!(bench.app.refusals.take_toast().is_none());
    assert_eq!(rechecks.load(Ordering::Acquire), 1);

    // Already closing skips open() and suppresses refusal output.
    bench.app.shut_down();
    let after_close = super::super::open_wrapper_installer(
        bench.app.plat.as_ref(),
        &bench.app.state,
        &bench.app.refusals,
        "Harbor",
        true,
        || panic!("open must not run once closing"),
    );
    assert!(after_close.is_none());
    super::super::refuse_wrapper(
        bench.app.plat.as_ref(),
        &bench.app.state,
        &bench.app.refusals,
        "Harbor",
        Fault::of_io(&err),
        true,
    );
    assert!(bench.app.refusals.take_toast().is_none());
    assert!(!has_note(&bench, &Note::install_refused("Harbor", Fault::of_io(&err))));
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
}
