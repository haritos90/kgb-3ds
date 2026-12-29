//! Hardening regression tests for retro ROM installation.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{CoreInfo, CoreMode, Media, Runner, Starts, Title, Titles};
use ui::Label;
use ui::model::{Bottom, Key};

use super::fixtures::{seed_kct, seed_sd_titles, seed_sd_titles_only};
use super::support::CertPlat;
use super::{DEST_ROM, DOWNLOAD_ROM, WRAPPER_ID, install_cell, open_folder, put};
use crate::language;
use crate::nav::files::actions::{Action, position};
use crate::nav::tests::{choose, select};
use crate::tests::{Installed, wait_until};
use crate::whole::FsExt;

fn sd_wrapper(id: u64, path: &str, core: &str, is_there: Option<bool>) -> Title {
    let info = CoreInfo { key: core.into(), version: Some(1), mode: CoreMode::Own };
    let starts = Starts { path: path.into(), is_there, runner: Runner::Core(info), ..Starts::default() };
    Title { id, media: Some(Media::Sd), starts: Some(Arc::new(starts)), ..Title::default() }
}

fn fill_sd(count: usize) -> Vec<Title> {
    (0..count as u64)
        .map(|i| Title { id: 0x0004_0000_0F01_0000 + (i << 8), media: Some(Media::Sd), ..Title::default() })
        .collect()
}

#[test]
fn settling_holds_across_all_phases_and_releases_on_spawn_failure() {
    let (mut bench, hooks) = CertPlat::bench_with_hooks("retro-settle-phases", true, true);
    bench.app.should_serve = false;
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-SETTLE");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    // Spawn failure releases work guard and single-flight flag.
    bench.fake.is_full.store(true, Ordering::Relaxed);
    choose(&mut bench, "Starlight.gbc", Action::Install);
    let toast = bench.app.refusals.take_toast().expect("NoThread toast");
    assert!(toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::NoThread.into())), "{:?}", toast.values);
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
    assert!(!bench.app.retro_install_busy.load(Ordering::Acquire));
    bench.fake.is_full.store(false, Ordering::Relaxed);

    // Pause every worker phase to prove settling stays true.
    let pre_copy = bench.fake.lane_pause.hold();
    hooks.titles_gate.close();
    hooks.cert_gate.close();
    hooks.recheck_gate.close();

    choose(&mut bench, "Starlight.gbc", Action::Install);
    assert!(bench.app.is_at_work() && bench.app.is_settling(), "pre-copy phase");

    drop(pre_copy);
    wait_until(|| hooks.titles_gate.calls() == 1, "reached titles gate after copy");
    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-SETTLE");
    assert!(bench.app.is_at_work() && bench.app.is_settling(), "between copy and wrapper");

    hooks.titles_gate.release();
    wait_until(|| hooks.cert_gate.calls() == 1, "reached cert gate during wrapper build");
    assert!(bench.app.is_at_work() && bench.app.is_settling(), "during wrapper install");

    hooks.cert_gate.release();
    wait_until(|| hooks.recheck_gate.calls() == 1, "reached recheck gate after merge");
    assert!(bench.app.is_at_work() && bench.app.is_settling(), "during post-merge recheck");

    hooks.recheck_gate.release();
    wait_until(|| !bench.app.is_settling(), "retro install settled");
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
    assert!(!bench.app.retro_install_busy.load(Ordering::Acquire));
    assert_eq!(bench.fake.host.titles(false).unwrap().len(), 1);
}

#[test]
fn shut_down_after_copy_aborts_before_wrapper_installation() {
    let (mut bench, hooks) = CertPlat::bench_with_hooks("retro-shutdown-abort", true, true);
    bench.app.should_serve = false;
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-CLOSING");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    hooks.titles_gate.close();
    choose(&mut bench, "Starlight.gbc", Action::Install);
    wait_until(|| hooks.titles_gate.calls() == 1, "copy completed before shutdown");
    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-CLOSING");
    assert!(bench.app.is_at_work() && bench.app.is_settling());

    // Teardown starts before wrapper installation begins.
    bench.app.shut_down();
    hooks.titles_gate.release();
    wait_until(|| !bench.app.is_settling(), "worker exited cleanly on shutdown");

    assert!(!bench.app.is_at_work());
    assert_eq!(hooks.cert_gate.calls(), 0, "must not load certs during shutdown");
    assert!(bench.fake.host.install_modes.locked().is_empty(), "must not install AM title on shutdown");
    assert!(bench.fake.host.titles(false).unwrap().is_empty());
    assert!(bench.app.refusals.take_toast().is_none(), "shutdown aborts quietly");
}

#[test]
fn concurrent_install_refused_with_already_running_and_caps_at_300() {
    let (mut bench, hooks) = CertPlat::bench_with_hooks("retro-concurrent-299", true, true);
    bench.app.should_serve = false;
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-ONE");
    put(bench.app.sd.as_ref(), "/downloads/Harbor.gbc", b"GBC-TWO");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &fill_sd(299));
    open_folder(&mut bench, "/downloads");

    hooks.cert_gate.close();
    choose(&mut bench, "Starlight.gbc", Action::Install);
    wait_until(|| hooks.cert_gate.calls() == 1, "first install paused in wrapper build");

    // Second concurrent install must refuse with AlreadyRunning.
    choose(&mut bench, "Harbor.gbc", Action::Install);
    let toast = bench.app.refusals.take_toast().expect("AlreadyRunning toast");
    assert!(
        toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::AlreadyRunning.into())),
        "{:?}",
        toast.values
    );
    assert!(bench.app.sd.stat("/roms/gb/Harbor.gbc").is_err(), "refused install does not copy");

    hooks.cert_gate.release();
    wait_until(|| !bench.app.is_settling(), "first install finished");
    assert_eq!(bench.fake.host.titles(false).unwrap().len(), 300, "299 -> 300, never 301");
    assert!(!bench.app.retro_install_busy.load(Ordering::Acquire));

    // Gate is clear after first finishes; 300 cap holds.
    bench.fake.workers_apart.store(false, Ordering::Relaxed);
    choose(&mut bench, "Harbor.gbc", Action::Install);
    assert_eq!(bench.app.sd.read_all("/roms/gb/Harbor.gbc").unwrap(), b"GBC-TWO");
    assert_eq!(bench.fake.host.titles(false).unwrap().len(), 300);
    let full_toast = bench.app.refusals.take_toast().expect("HOME Menu full toast");
    assert_eq!(full_toast.values, [language::string(Label::PromptHomeLimitTitle)]);
}

#[test]
fn post_forget_unread_sd_titles_refuse_duplicate_wrapper() {
    let (mut bench, hooks) = CertPlat::bench_with_hooks("retro-unread-post-forget", true, true);
    hooks.unread_on_forget.store(true, Ordering::Release);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-FIRST");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();
    let after_first = bench.app.plat.titles(false).unwrap();
    assert_eq!(after_first.len(), 1);
    assert!(after_first[0].is_reading(), "forget_titles leaves SD title Stage::Listed");

    // Re-triggering before scan finishes refuses instead of duplicating.
    open_folder(&mut bench, "/roms/gb");
    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    let toast = bench.app.refusals.take_toast().expect("TitlesUnread toast");
    assert!(
        toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::TitlesUnread.into())),
        "{:?}",
        toast.values
    );
    assert_eq!(bench.fake.host.install_modes.locked().len(), 1, "no duplicate second wrapper");
    assert_eq!(bench.fake.host.titles(false).unwrap().len(), 1);
}

#[test]
fn orphaned_wrapper_copies_rom_without_duplicating_wrapper() {
    let (mut bench, rechecks) = CertPlat::bench("retro-orphaned-wrapper", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-REVIVED");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    // Destination ROM is missing so check_games marks is_there false.
    let orphan = sd_wrapper(WRAPPER_ID, DEST_ROM, "gambatte", Some(false));
    seed_sd_titles(&bench, &[orphan]);
    open_folder(&mut bench, "/downloads");

    let cell = install_cell(&mut bench, "Starlight.gbc");
    assert!(cell.is_enabled);
    assert_eq!(cell.label, language::string(Label::ActionCopyTo));
    assert_eq!(cell.value, "/roms/gb");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-REVIVED");
    assert!(bench.fake.host.install_modes.locked().is_empty(), "must not install duplicate wrapper");
    assert_eq!(bench.fake.host.titles(false).unwrap().len(), 1);
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    assert!(bench.app.refusals.take_toast().is_none());
}

#[test]
fn options_ui_and_input_agree_under_known_sd_without_nand() {
    // Part A: 300 SD titles under relist_without_nand.
    let (mut bench, _) = CertPlat::bench("retro-known-sd-300", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-KNOWN-SD");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    let installed: Vec<Installed> = (0..300u64)
        .map(|i| Installed { id: 0x0004_0000_0F01_0000 + (i << 8), media: Media::Sd, version: 0, product: "" })
        .collect();
    bench.relist_without_nand(&installed);
    for item in &installed {
        bench.fake.host.add_title(Title { id: item.id, media: Some(Media::Sd), ..Title::default() });
    }
    open_folder(&mut bench, "/downloads");

    let cell = install_cell(&mut bench, "Starlight.gbc");
    assert!(cell.is_enabled);
    assert_eq!(cell.label, language::string(Label::ActionCopyTo), "UI must see Known::Sd 300 cap");
    assert_eq!(cell.value, "/roms/gb");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();
    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-KNOWN-SD");
    assert!(bench.fake.host.install_modes.locked().is_empty());

    // Existing SD wrapper under Known::Sd disables UI and input.
    let (mut bench2, _) = CertPlat::bench("retro-known-sd-wrap", true, true);
    put(bench2.app.sd.as_ref(), DEST_ROM, b"GBC-IN-PLACE");
    seed_kct(bench2.app.sd.as_ref(), "gambatte", "gb,gbc");
    let wrapper = sd_wrapper(WRAPPER_ID, DEST_ROM, "gambatte", Some(true));
    seed_sd_titles_only(&bench2, &[wrapper]);
    open_folder(&mut bench2, "/roms/gb");

    select(&mut bench2, "Starlight.gbc");
    bench2.press(Key::X);
    let (_, bottom) = bench2.screens();
    let Bottom::Grid(grid) = bottom.body else { panic!("expected Options grid") };
    assert!(!grid.cells[position(Action::Install)].is_enabled, "UI disables Install under Known::Sd");
    bench2.press(Key::B);

    choose(&mut bench2, "Starlight.gbc", Action::Install);
    bench2.screens();
    assert!(bench2.fake.host.install_modes.locked().is_empty(), "input agrees and does not install");
    assert!(bench2.app.refusals.take_toast().is_none());
}

#[test]
fn worker_completion_marks_signals_finished_on_success_and_refusal() {
    // Success path wakes UI immediately.
    let (mut bench, _) = CertPlat::bench("retro-signal-ok", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-SIG-OK");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_sd_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");
    let _ = bench.app.signals.take_finished();

    choose(&mut bench, "Starlight.gbc", Action::Install);
    assert!(bench.app.signals.take_finished(), "worker completion signals UI on success");

    // Refusal path (missing KCT) wakes UI immediately.
    let (mut bench_fail, _) = CertPlat::bench("retro-signal-fail", true, true);
    put(bench_fail.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-SIG-FAIL");
    seed_sd_titles(&bench_fail, &[]);
    open_folder(&mut bench_fail, "/downloads");
    let _ = bench_fail.app.signals.take_finished();

    choose(&mut bench_fail, "Starlight.gbc", Action::Install);
    assert!(bench_fail.app.signals.take_finished(), "worker completion signals UI on refusal");
    assert!(bench_fail.app.refusals.take_toast().is_some());
}
