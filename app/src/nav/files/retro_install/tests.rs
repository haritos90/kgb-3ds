//! End-to-end tests for Files Options retro ROM installation.

mod fixtures;
mod hardening;
mod held;
mod support;
mod sync;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::emu::GlobalDefault;
use server::emu::prefs::{LaunchTarget, Prefs, SystemOverride};
use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{CoreInfo, CoreMode, Fs, InstallMode, Media, Runner, Starts, Title, Titles};
use server::state::{Finished, JobEnd, Kind};
use server::wrap::is_safe_title_id;
use server::wrap::sync::jobs::{EMU_PREFS_PATH, load_prefs};
use ui::Label;
use ui::model::{Bottom, Cell, Key, Tab, Touch};

use self::fixtures::{seed_kct, seed_sd_titles};
use self::support::CertPlat;
use crate::language;
use crate::nav::files::actions::{Action, position};
use crate::nav::tests::{choose, select};
use crate::tests::Bench;
use crate::whole::FsExt;

const DOWNLOAD_ROM: &str = "/downloads/Starlight.gbc";
const DEST_ROM: &str = "/roms/gb/Starlight.gbc";
const WRAPPER_ID: u64 = 0x0004_0000_0F12_3400;

fn put(sd: &dyn Fs, path: &str, bytes: &[u8]) {
    sd.mkdirs(server::paths::parent(path)).unwrap();
    sd.write_all(path, bytes).unwrap();
}

/// Opens Files at `folder` to inspect entries.
fn open_folder(bench: &mut Bench, folder: &str) {
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    bench.nav.files.show(&server::paths::join(folder, "placeholder"));
    bench.screens();
    bench.screens();
}

fn install_cell(bench: &mut Bench, name: &str) -> Cell {
    select(bench, name);
    bench.press(Key::X);
    let (_, bottom) = bench.screens();
    let Bottom::Grid(grid) = bottom.body else { panic!("expected Options grid") };
    let cell = grid.cells[position(Action::Install)].clone();
    bench.press(Key::B);
    cell
}

fn seed_titles(bench: &Bench, titles: &[Title]) {
    seed_sd_titles(bench, titles);
}

#[test]
fn download_with_cached_kct_copies_rom_builds_wrapper_updates_prefs_and_rechecks() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-full", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-ROM-BYTES");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    let cell = install_cell(&mut bench, "Starlight.gbc");
    assert!(cell.is_enabled);
    assert!(!cell.opens_more);
    assert_eq!(cell.label, language::string(Label::ActionInstall));
    assert_eq!(cell.value, language::string(Label::FlagHomeMenu));

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-ROM-BYTES");
    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace]);
    let installed = bench.fake.host.titles(false).unwrap();
    assert_eq!(installed.len(), 1);
    assert!(is_safe_title_id(installed[0].id));
    let expected_target = LaunchTarget::HomeIcon { core: Some("gambatte".into()) };
    assert_eq!(load_prefs(bench.app.sd.as_ref()).game(DEST_ROM), Some(&expected_target));
    assert_eq!(bench.app.emu_prefs.current().game(DEST_ROM), Some(&expected_target));
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    assert!(bench.app.refusals.take_toast().is_none());
}

#[test]
fn missing_kct_keeps_copied_rom_intact_reports_core_missing_and_rechecks() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-missing-kct", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-ROM-BYTES");
    seed_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    // Copied ROM must remain intact when template is absent.
    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-ROM-BYTES");
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert!(bench.app.sd.stat(EMU_PREFS_PATH).is_err());
    assert_eq!(rechecks.load(Ordering::Acquire), 1);

    let toast = bench.app.refusals.take_toast().expect("CoreMissing toast");
    assert!(toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::CoreMissing.into())), "{:?}", toast.values);
    let ended = bench.app.state.finished();
    assert!(ended.iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.job.kind == Kind::Copy && done.end == JobEnd::Done
    )));
    assert!(ended.iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.job.kind == Kind::Install && done.end == JobEnd::Failed(Failure::CoreMissing.into())
    )));
}

#[test]
fn rom_already_in_folder_skips_copy_and_builds_wrapper_then_disables_install() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-in-folder", true, true);
    put(bench.app.sd.as_ref(), DEST_ROM, b"GBC-IN-PLACE");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_titles(&bench, &[]);
    open_folder(&mut bench, "/roms/gb");

    let cell = install_cell(&mut bench, "Starlight.gbc");
    assert!(cell.is_enabled);
    assert_eq!(cell.label, language::string(Label::ActionInstall));
    assert_eq!(cell.value, language::string(Label::FlagHomeMenu));

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    let jobs: Vec<Kind> = bench
        .app
        .state
        .finished()
        .into_iter()
        .filter_map(|item| match item {
            Finished::Job(done) if done.job.kind != Kind::TitleScan => Some(done.job.kind),
            _ => None,
        })
        .collect();
    assert_eq!(jobs, [Kind::Install], "no copy job for in-folder ROM");
    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace]);
    assert_eq!(rechecks.load(Ordering::Acquire), 1);

    // Existing SD wrapper disables Install.
    let info = CoreInfo { key: "gambatte".into(), version: Some(1), mode: CoreMode::Own };
    let starts =
        Starts { path: DEST_ROM.into(), is_there: Some(true), runner: Runner::Core(info), ..Starts::default() };
    let wrapper = Title { id: WRAPPER_ID, media: Some(Media::Sd), starts: Some(Arc::new(starts)), ..Title::default() };
    seed_titles(&bench, &[wrapper]);
    let after = install_cell(&mut bench, "Starlight.gbc");
    assert!(!after.is_enabled, "Install disabled when wrapper exists");
}

#[test]
fn rom_folder_pref_copies_only_without_building_wrapper() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-rom-folder", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-FOLDER-ONLY");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_titles(&bench, &[]);
    let mut prefs = Prefs::default();
    prefs.global = GlobalDefault::RomFolder;
    bench.app.emu_prefs.apply(&bench.app, prefs);
    open_folder(&mut bench, "/downloads");

    let cell = install_cell(&mut bench, "Starlight.gbc");
    assert!(cell.is_enabled);
    assert!(!cell.opens_more);
    assert_eq!(cell.label, language::string(Label::ActionCopyTo));
    assert_eq!(cell.value, "/roms/gb");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-FOLDER-ONLY");
    assert!(bench.fake.host.install_modes.locked().is_empty(), "RomFolder never builds wrapper");
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    assert!(bench.app.refusals.take_toast().is_none());

    // Inside /roms/gb under RomFolder, Install is disabled.
    open_folder(&mut bench, "/roms/gb");
    assert!(!install_cell(&mut bench, "Starlight.gbc").is_enabled);
}

#[test]
fn destination_clash_refuses_without_clobbering_existing_rom() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-clash", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"NEW-COPY");
    put(bench.app.sd.as_ref(), DEST_ROM, b"ORIGINAL-KEPT");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    seed_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"ORIGINAL-KEPT");
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert_eq!(rechecks.load(Ordering::Acquire), 0);
    let toast = bench.app.refusals.take_toast().expect("Exists refusal toast");
    assert!(toast.values[0].eq_ignore_ascii_case(&language::cause(&Failure::Exists.into())), "{:?}", toast.values);
}

#[test]
fn home_menu_300_cap_copies_rom_without_exceeding_300_titles() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-300-cap", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-AT-300");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    let full: Vec<Title> = (0..300u64)
        .map(|i| Title { id: 0x0004_0000_0F01_0000 + (i << 8), media: Some(Media::Sd), ..Title::default() })
        .collect();
    seed_titles(&bench, &full);
    open_folder(&mut bench, "/downloads");

    let cell = install_cell(&mut bench, "Starlight.gbc");
    assert!(cell.is_enabled);
    assert_eq!(cell.label, language::string(Label::ActionCopyTo), "cell={cell:?}");
    assert_eq!(cell.value, "/roms/gb");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-AT-300");
    assert!(bench.fake.host.install_modes.locked().is_empty(), "must not exceed 300 titles");
    assert_eq!(bench.fake.host.titles(false).unwrap().len(), 300);
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    let toast = bench.app.refusals.take_toast().expect("HOME Menu full toast");
    assert_eq!(toast.values, [language::string(Label::PromptHomeLimitTitle)]);
}

#[test]
fn old_3ds_snes_copies_to_folder_and_system_off_disables_install() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-old-3ds", false, true);
    put(bench.app.sd.as_ref(), "/downloads/Lantern.sfc", b"SNES-OLD-3DS");
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-OFF");
    seed_titles(&bench, &[]);
    let mut prefs = Prefs::default();
    assert!(prefs.set_system("gbc", SystemOverride::Off));
    bench.app.emu_prefs.apply(&bench.app, prefs);
    open_folder(&mut bench, "/downloads");

    // Off system disables Install even outside its folder.
    assert!(!install_cell(&mut bench, "Starlight.gbc").is_enabled);

    // Old 3DS SNES copies to /roms/snes for Snes9x3ds.
    let snes = install_cell(&mut bench, "Lantern.sfc");
    assert!(snes.is_enabled);
    assert_eq!(snes.label, language::string(Label::ActionCopyTo));
    assert_eq!(snes.value, "/roms/snes");
    choose(&mut bench, "Lantern.sfc", Action::Install);
    bench.screens();
    assert_eq!(bench.app.sd.read_all("/roms/snes/Lantern.sfc").unwrap(), b"SNES-OLD-3DS");
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
}

#[test]
fn unread_titles_still_enforce_live_300_cap_on_worker() {
    let (mut bench, rechecks) = CertPlat::bench("retro-install-toctou-300", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-TOCTOU");
    seed_kct(bench.app.sd.as_ref(), "gambatte", "gb,gbc");
    // Host has 300 SD titles, while Listing stays unread.
    for i in 0..300u64 {
        bench.fake.host.add_title(Title {
            id: 0x0004_0000_0F01_0000 + (i << 8),
            media: Some(Media::Sd),
            ..Title::default()
        });
    }
    open_folder(&mut bench, "/downloads");

    choose(&mut bench, "Starlight.gbc", Action::Install);
    bench.screens();

    assert_eq!(bench.app.sd.read_all(DEST_ROM).unwrap(), b"GBC-TOCTOU");
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert_eq!(bench.fake.host.titles(false).unwrap().len(), 300);
    assert_eq!(rechecks.load(Ordering::Acquire), 1);
    let toast = bench.app.refusals.take_toast().expect("HOME Menu full toast");
    assert_eq!(toast.values, [language::string(Label::PromptHomeLimitTitle)]);
}

#[test]
fn opening_options_on_retro_rom_never_blocks_main_thread() {
    let (mut bench, _) = CertPlat::bench("retro-install-nonblocking", true, true);
    put(bench.app.sd.as_ref(), DOWNLOAD_ROM, b"GBC-ROM");
    seed_titles(&bench, &[]);
    open_folder(&mut bench, "/downloads");

    bench.fake.guard.arm();
    let cell = install_cell(&mut bench, "Starlight.gbc");
    bench.fake.guard.disarm();
    assert!(cell.is_enabled);
    assert_eq!(cell.value, language::string(Label::FlagHomeMenu));
}
