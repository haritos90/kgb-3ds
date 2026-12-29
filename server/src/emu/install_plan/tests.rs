use std::sync::Arc;

use super::*;
use crate::emu::prefs::{LaunchTarget, Prefs, SystemOverride};
use crate::emu::{GlobalDefault, StandaloneEmu};
use crate::platform::{CoreInfo, CoreMode, Media, Runner, Starts, Title};
use crate::retroarch::System;

const WRAPPER_ID: u64 = 0x0004_0000_0F12_3400;

fn sd_title(id: u64) -> Title {
    Title { id, media: Some(Media::Sd), size: 4096, ..Title::default() }
}

fn wrapper_title(id: u64, media: Media, rom_path: &str, core: &str, is_there: Option<bool>) -> Title {
    let info = CoreInfo { key: core.into(), version: Some(1), mode: CoreMode::Own };
    let starts = Starts { path: rom_path.into(), is_there, runner: Runner::Core(info), ..Starts::default() };
    Title { id, media: Some(media), size: 4096, starts: Some(Arc::new(starts)), ..Title::default() }
}

fn fill_sd_titles(count: usize) -> Vec<Title> {
    (0..count as u64).map(|i| sd_title(0x0004_0000_0F01_0000 + (i << 8))).collect()
}

#[test]
fn plans_systems_across_new_and_old_3ds_defaults() {
    let prefs = Prefs::default();

    // GB and GBC both use /roms/gb and gambatte.
    for (rom, system, key) in
        [("/downloads/Pebble Quest.gb", System::Gb, "gb"), ("/downloads/Starlight.gbc", System::Gbc, "gbc")]
    {
        for model in [ConsoleModel::New3ds, ConsoleModel::Old3ds] {
            let plan = plan_retro_install(rom, system, &prefs, model, &[]).unwrap();
            assert_eq!(plan.emu_key, key);
            assert_eq!(plan.dest_dir, "/roms/gb");
            assert!(plan.needs_copy);
            assert_eq!(plan.dest_path, format!("/roms/gb/{}", paths::name(rom)));
            assert_eq!(plan.install_home_icon.as_deref(), Some("gambatte"));
            assert!(plan.is_actionable());
        }
    }

    // NES uses fceumm on New 3DS, quicknes on Old 3DS.
    let nes_new = plan_retro_install("/downloads/Harbor.nes", System::Nes, &prefs, ConsoleModel::New3ds, &[]).unwrap();
    let nes_old = plan_retro_install("/downloads/Harbor.nes", System::Nes, &prefs, ConsoleModel::Old3ds, &[]).unwrap();
    assert_eq!((nes_new.emu_key, nes_new.dest_dir.as_str()), ("nes", "/roms/nes"));
    assert_eq!(nes_new.install_home_icon.as_deref(), Some("fceumm"));
    assert_eq!(nes_old.install_home_icon.as_deref(), Some("quicknes"));

    // FDS maps to fds key and fceumm on both models.
    for model in [ConsoleModel::New3ds, ConsoleModel::Old3ds] {
        let fds = plan_retro_install("/downloads/Moon Disk.fds", System::Nes, &prefs, model, &[]).unwrap();
        assert_eq!(fds.emu_key, "fds");
        assert_eq!(fds.dest_dir, "/roms/nes");
        assert_eq!(fds.dest_path, "/roms/nes/Moon Disk.fds");
        assert_eq!(fds.install_home_icon.as_deref(), Some("fceumm"));
        assert_eq!(fds.plan.required_bios, &["disksys.rom"]);
    }

    // SNES builds icon on New 3DS, copies on Old 3DS.
    let snes_new =
        plan_retro_install("/downloads/Lantern.sfc", System::Snes, &prefs, ConsoleModel::New3ds, &[]).unwrap();
    let snes_old =
        plan_retro_install("/downloads/Lantern.sfc", System::Snes, &prefs, ConsoleModel::Old3ds, &[]).unwrap();
    assert_eq!(snes_new.install_home_icon.as_deref(), Some("snes9x2010"));
    assert_eq!(snes_new.dest_path, "/roms/snes/Lantern.sfc");
    assert_eq!(snes_old.plan.mode, InstallMode::Standalone(StandaloneEmu::Snes9x3ds));
    assert_eq!(snes_old.install_home_icon, None);
    assert!(snes_old.needs_copy && snes_old.is_actionable());

    // Mega Drive: genesis_plus_gx on New 3DS, picodrive on Old 3DS.
    let md_new = plan_retro_install("/downloads/Comet.gen", System::Md, &prefs, ConsoleModel::New3ds, &[]).unwrap();
    let md_old = plan_retro_install("/downloads/Comet.gen", System::Md, &prefs, ConsoleModel::Old3ds, &[]).unwrap();
    assert_eq!((md_new.dest_dir.as_str(), md_new.install_home_icon.as_deref()), ("/roms/gen", Some("genesis_plus_gx")));
    assert_eq!((md_old.dest_dir.as_str(), md_old.install_home_icon.as_deref()), ("/roms/gen", Some("picodrive")));

    // PCE: New 3DS builds mednafen_pce_fast; Old 3DS copies for TemperPce.
    let pce_new = plan_retro_install("/downloads/Orbit.pce", System::Pce, &prefs, ConsoleModel::New3ds, &[]).unwrap();
    let pce_old = plan_retro_install("/downloads/Orbit.pce", System::Pce, &prefs, ConsoleModel::Old3ds, &[]).unwrap();
    assert_eq!(
        (pce_new.dest_dir.as_str(), pce_new.install_home_icon.as_deref()),
        ("/roms/tg16", Some("mednafen_pce_fast"))
    );
    assert_eq!(pce_old.plan.mode, InstallMode::Standalone(StandaloneEmu::TemperPce));
    assert_eq!(pce_old.install_home_icon, None);
    assert!(pce_old.needs_copy);

    // Virtual Boy copies for Red Viper without icon by default.
    for model in [ConsoleModel::New3ds, ConsoleModel::Old3ds] {
        let vb = plan_retro_install("/downloads/Volley.vb", System::Vb, &prefs, model, &[]).unwrap();
        assert_eq!(vb.plan.mode, InstallMode::Standalone(StandaloneEmu::RedViper));
        assert_eq!(vb.dest_path, "/roms/vb/Volley.vb");
        assert!(vb.needs_copy && vb.install_home_icon.is_none());
    }
}

#[test]
fn handles_psx_n64_and_unsupported_on_old_3ds() {
    let prefs = Prefs::default();

    // PS1 builds icon on New 3DS, blocked on Old 3DS.
    let psx_new = plan_for_key(
        "/downloads/Prism.chd",
        "psx",
        default_rom_folder("psx").unwrap(),
        &prefs,
        ConsoleModel::New3ds,
        &[],
    )
    .unwrap();
    assert_eq!(psx_new.dest_path, "/roms/psx/Prism.chd");
    assert!(psx_new.needs_copy);
    assert_eq!(psx_new.install_home_icon.as_deref(), Some("pcsx_rearmed"));

    let psx_old = plan_for_key(
        "/downloads/Prism.chd",
        "psx",
        default_rom_folder("psx").unwrap(),
        &prefs,
        ConsoleModel::Old3ds,
        &[],
    )
    .unwrap();
    assert_eq!(psx_old.plan.support, Support::UnsupportedOnOld3ds);
    assert!(!psx_old.needs_copy);
    assert_eq!(psx_old.install_home_icon, None);
    assert!(!psx_old.is_actionable());

    // Even forced override cannot enable UnsupportedOnOld3ds.
    let mut forced = Prefs::default();
    assert!(
        forced
            .set_system("psx", SystemOverride::Concrete(LaunchTarget::HomeIcon { core: Some("pcsx_rearmed".into()) }))
    );
    let psx_forced =
        plan_for_key("/downloads/Prism.chd", "psx", "/roms/psx", &forced, ConsoleModel::Old3ds, &[]).unwrap();
    assert!(!psx_forced.is_actionable());

    // N64 routes to DaedalusX64 dedicated ROM folder on New 3DS.
    let n64_new = plan_for_key(
        "/downloads/Valley.z64",
        "n64",
        default_rom_folder("n64").unwrap(),
        &prefs,
        ConsoleModel::New3ds,
        &[],
    )
    .unwrap();
    assert_eq!(n64_new.dest_dir, "/3ds/DaedalusX64/Roms");
    assert_eq!(n64_new.dest_path, "/3ds/DaedalusX64/Roms/Valley.z64");
    assert!(n64_new.needs_copy && n64_new.install_home_icon.is_none());

    let n64_inside =
        plan_for_key("/3ds/daedalusx64/roms/Valley.z64", "n64", "/roms/n64", &prefs, ConsoleModel::New3ds, &[])
            .unwrap();
    assert!(!n64_inside.needs_copy && !n64_inside.is_actionable());

    let n64_old = plan_for_key("/downloads/Valley.z64", "n64", "/roms/n64", &prefs, ConsoleModel::Old3ds, &[]).unwrap();
    assert!(!n64_old.is_actionable());
}

#[test]
fn detects_in_folder_roms_case_insensitively_and_existing_wrappers() {
    let prefs = Prefs::default();

    // Case-insensitive folder match keeps original rom_path.
    let upper = plan_retro_install("/ROMS/GB/Starlight.gbc", System::Gbc, &prefs, ConsoleModel::New3ds, &[]).unwrap();
    assert!(!upper.needs_copy);
    assert_eq!(upper.dest_path, "/ROMS/GB/Starlight.gbc");
    assert_eq!(upper.install_home_icon.as_deref(), Some("gambatte"));
    assert!(upper.is_actionable());

    // Subfolder inside system folder needs no copy.
    let nested =
        plan_retro_install("/roms/gb/Favorites/Starlight.gbc", System::Gbc, &prefs, ConsoleModel::New3ds, &[]).unwrap();
    assert!(!nested.needs_copy);
    assert_eq!(nested.dest_path, "/roms/gb/Favorites/Starlight.gbc");
    assert_eq!(nested.install_home_icon.as_deref(), Some("gambatte"));

    // Existing SD wrapper disables icon build in folder.
    let existing = wrapper_title(WRAPPER_ID, Media::Sd, "/roms/gb/starlight.gbc", "gambatte", Some(true));
    let wrapped =
        plan_retro_install("/ROMS/GB/Starlight.gbc", System::Gbc, &prefs, ConsoleModel::New3ds, &[existing]).unwrap();
    assert_eq!(wrapped.existing_wrapper, Some(WRAPPER_ID));
    assert_eq!(wrapped.install_home_icon, None);
    assert!(!wrapped.is_actionable());

    // Missing, unverified, or NAND entries do not block building.
    for ignored in [
        wrapper_title(WRAPPER_ID, Media::Sd, "/roms/gb/Starlight.gbc", "gambatte", Some(false)),
        wrapper_title(WRAPPER_ID, Media::Sd, "/roms/gb/Starlight.gbc", "gambatte", None),
        wrapper_title(WRAPPER_ID, Media::Nand, "/roms/gb/Starlight.gbc", "gambatte", Some(true)),
    ] {
        let plan = plan_retro_install("/roms/gb/Starlight.gbc", System::Gbc, &prefs, ConsoleModel::New3ds, &[ignored])
            .unwrap();
        assert_eq!(plan.existing_wrapper, None);
        assert_eq!(plan.install_home_icon.as_deref(), Some("gambatte"));
    }
}

#[test]
fn enforces_home_menu_300_title_cap() {
    let prefs = Prefs::default();

    let below = fill_sd_titles(299);
    let plan_ok =
        plan_retro_install("/downloads/Starlight.gbc", System::Gbc, &prefs, ConsoleModel::New3ds, &below).unwrap();
    assert!(!plan_ok.home_limit_exceeded);
    assert_eq!(plan_ok.install_home_icon.as_deref(), Some("gambatte"));

    let full = fill_sd_titles(300);
    let plan_full =
        plan_retro_install("/downloads/Starlight.gbc", System::Gbc, &prefs, ConsoleModel::New3ds, &full).unwrap();
    assert!(plan_full.home_limit_exceeded);
    assert!(plan_full.needs_copy);
    assert_eq!(plan_full.install_home_icon.as_deref(), Some("gambatte"));
    assert!(plan_full.is_actionable());

    // NAND titles never count against the 300 SD title pool.
    let nand_only: Vec<Title> = (0..300u64)
        .map(|i| Title { id: 0x0004_8004_4B47_0000 + i, media: Some(Media::Nand), ..Title::default() })
        .collect();
    let plan_nand =
        plan_retro_install("/downloads/Starlight.gbc", System::Gbc, &prefs, ConsoleModel::New3ds, &nand_only).unwrap();
    assert!(!plan_nand.home_limit_exceeded);
}

#[test]
fn honors_rom_folder_shared_core_standalone_off_and_core_gating() {
    // Global RomFolder copies outside folder and is no-op inside.
    let mut rom_folder = Prefs::default();
    rom_folder.global = GlobalDefault::RomFolder;
    let out =
        plan_retro_install("/downloads/Starlight.gbc", System::Gbc, &rom_folder, ConsoleModel::New3ds, &[]).unwrap();
    assert!(out.needs_copy && out.install_home_icon.is_none() && out.is_actionable());
    let inside =
        plan_retro_install("/roms/gb/Starlight.gbc", System::Gbc, &rom_folder, ConsoleModel::New3ds, &[]).unwrap();
    assert!(!inside.needs_copy && inside.install_home_icon.is_none() && !inside.is_actionable());

    // SharedCoreIcon enables icon creation when allowed.
    let mut shared = Prefs::default();
    shared.global = GlobalDefault::SharedCoreIcon;
    let shared_plan =
        plan_retro_install("/roms/gb/Starlight.gbc", System::Gbc, &shared, ConsoleModel::New3ds, &[]).unwrap();
    assert_eq!(shared_plan.install_home_icon.as_deref(), Some("gambatte"));

    // Per-system Off disables both copying and wrapper creation.
    let mut off = Prefs::default();
    assert!(off.set_system("gbc", SystemOverride::Off));
    let off_plan =
        plan_retro_install("/downloads/Starlight.gbc", System::Gbc, &off, ConsoleModel::New3ds, &[]).unwrap();
    assert!(!off_plan.needs_copy && off_plan.install_home_icon.is_none() && !off_plan.is_actionable());

    // Old 3DS blocks manual New-3DS-only core override while allowing copy.
    let mut n3ds_core = Prefs::default();
    assert!(
        n3ds_core
            .set_system("snes", SystemOverride::Concrete(LaunchTarget::HomeIcon { core: Some("snes9x2010".into()) }))
    );
    let blocked =
        plan_retro_install("/downloads/Lantern.sfc", System::Snes, &n3ds_core, ConsoleModel::Old3ds, &[]).unwrap();
    assert!(blocked.needs_copy && blocked.install_home_icon.is_none());

    let mut old_core = Prefs::default();
    assert!(
        old_core
            .set_system("snes", SystemOverride::Concrete(LaunchTarget::HomeIcon { core: Some("snes9x2005".into()) }))
    );
    let allowed =
        plan_retro_install("/downloads/Lantern.sfc", System::Snes, &old_core, ConsoleModel::Old3ds, &[]).unwrap();
    assert_eq!(allowed.install_home_icon.as_deref(), Some("snes9x2005"));

    // Core skipping a ROM ending copies ROM without broken wrapper.
    let sgb =
        plan_retro_install("/downloads/Pocket.sgb", System::Gb, &Prefs::default(), ConsoleModel::New3ds, &[]).unwrap();
    assert!(sgb.needs_copy && sgb.install_home_icon.is_none());
}

#[test]
fn rejects_non_sd_and_malformed_paths() {
    let prefs = Prefs::default();
    for bad in ["", "/", "/downloads/", "relative/Starlight.gbc", "/:ctrnand/Starlight.gbc", "/downloads/../a.gbc"] {
        assert_eq!(plan_retro_install(bad, System::Gbc, &prefs, ConsoleModel::New3ds, &[]), None, "{bad}");
    }
}
