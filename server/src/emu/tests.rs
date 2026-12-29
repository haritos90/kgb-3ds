use super::*;
use crate::retroarch::System;

#[test]
fn standalone_metadata_matches_verified_ids_and_capabilities() {
    assert_eq!(StandaloneEmu::RedViper.title_ids(), &[0x0004_0000_0FE7_CB00]);
    assert_eq!(StandaloneEmu::RedViper.product_code(), Some("CTR-P-R3DD"));
    assert_eq!(StandaloneEmu::RedViper.launch_capability(), LaunchCapability::RomFsForwarder);
    assert!(StandaloneEmu::RedViper.supports_romfs_forwarder());
    assert_eq!(StandaloneEmu::RedViper.achievements(), Achievements::None);

    assert_eq!(StandaloneEmu::Snes9x3ds.title_ids(), &[0x0004_0000_0038_4900]);
    assert_eq!(StandaloneEmu::Snes9x3ds.product_code(), Some("CTR-P-SNSX"));
    assert_eq!(StandaloneEmu::Snes9x3ds.achievements(), Achievements::SoftcoreOnly);
    assert_eq!(StandaloneEmu::Snes9x3ds.launch_capability(), LaunchCapability::MenuOnly);

    assert_eq!(StandaloneEmu::VirtuaNes.title_ids(), &[0x0004_0000_0038_4A00]);
    assert_eq!(StandaloneEmu::VirtuaNes.product_code(), Some("CTR-P-VNES"));
    assert_eq!(StandaloneEmu::TemperPce.title_ids(), &[0x0004_0000_0038_4B00]);
    assert_eq!(StandaloneEmu::TemperPce.product_code(), Some("CTR-P-TPCE"));
    assert_eq!(StandaloneEmu::PicoDrive3ds.title_ids(), &[0x0004_0000_0038_4C00]);
    assert_eq!(StandaloneEmu::PicoDrive3ds.product_code(), Some("CTR-P-PICO"));

    assert_eq!(StandaloneEmu::GameYob.title_ids(), &[0x0004_0000_0F80_0300, 0x0004_0000_0019_2700]);
    assert_eq!(StandaloneEmu::GameYob.product_code(), Some("CTR-P-GYOB"));

    assert_eq!(StandaloneEmu::Mgba.title_ids(), &[0x0004_0000_00D7_2100, 0x0004_0000_001A_1E00]);
    assert_eq!(StandaloneEmu::Mgba.product_code(), Some("CTR-P-MGBA"));
    assert_eq!(StandaloneEmu::Mgba.launch_capability(), LaunchCapability::DeliverArg);
    assert!(StandaloneEmu::Mgba.supports_romfs_forwarder());

    assert_eq!(StandaloneEmu::DaedalusX64.title_ids(), &[0x0004_0000_0DAE_D300]);
    assert_eq!(StandaloneEmu::DaedalusX64.product_code(), None);

    for emu in StandaloneEmu::ALL {
        assert_eq!(StandaloneEmu::parse(emu.key()), Some(emu));
    }
}

#[test]
fn hardware_defaults_match_old_and_new_3ds_matrix() {
    let new_home = |sys| default_plan(sys, ConsoleModel::New3ds, GlobalDefault::HomeIcon).unwrap();
    let old_home = |sys| default_plan(sys, ConsoleModel::Old3ds, GlobalDefault::HomeIcon).unwrap();

    // Virtual Boy uses Red Viper on both console models.
    for plan in [new_home("vb"), old_home("vb")] {
        assert_eq!(plan.mode, InstallMode::Standalone(StandaloneEmu::RedViper));
        assert_eq!(plan.core_key(), None);
        assert_eq!(plan.achievements, Achievements::None);
        assert_eq!(plan.support, Support::Recommended);
    }

    // SNES picks Snes9x 2010 or standalone Snes9x3ds.
    let snes_new = new_home("snes");
    assert_eq!((snes_new.mode, snes_new.core_key()), (InstallMode::HomeIcon, Some("snes9x2010")));
    assert_eq!(snes_new.achievements, Achievements::HardcoreAndSoftcore);
    let snes_old = old_home("snes");
    assert_eq!((snes_old.mode, snes_old.core_key()), (InstallMode::Standalone(StandaloneEmu::Snes9x3ds), None));
    assert_eq!(snes_old.achievements, Achievements::SoftcoreOnly);

    // PC Engine picks Beetle PCE or TemperPCE.
    let pce_new = new_home("pce");
    assert_eq!((pce_new.mode, pce_new.core_key()), (InstallMode::HomeIcon, Some("mednafen_pce_fast")));
    assert_eq!(pce_new.achievements, Achievements::HardcoreAndSoftcore);
    let pce_old = old_home("pce");
    assert_eq!((pce_old.mode, pce_old.core_key()), (InstallMode::Standalone(StandaloneEmu::TemperPce), None));
    assert_eq!(pce_old.achievements, Achievements::None);

    // GB and GBC use Gambatte on both models.
    for sys in ["gb", "gbc"] {
        for plan in [new_home(sys), old_home(sys)] {
            assert_eq!((plan.mode, plan.core_key()), (InstallMode::HomeIcon, Some("gambatte")));
            assert_eq!(plan.achievements, Achievements::HardcoreAndSoftcore);
        }
    }

    // NES picks FCEUmm on New, QuickNES on Old.
    assert_eq!(new_home("nes").core_key(), Some("fceumm"));
    assert_eq!(old_home("nes").core_key(), Some("quicknes"));

    // FDS uses FCEUmm on both and notes disksys.rom.
    for plan in [new_home("fds"), old_home("fds")] {
        assert_eq!((plan.mode, plan.core_key()), (InstallMode::HomeIcon, Some("fceumm")));
        assert_eq!(plan.required_bios, &["disksys.rom"]);
    }

    // Sega 8/16-bit systems switch cores on Old 3DS.
    for sys in ["md", "sms", "gg", "megacd"] {
        assert_eq!(new_home(sys).core_key(), Some("genesis_plus_gx"), "{sys}");
        assert_eq!(old_home(sys).core_key(), Some("picodrive"), "{sys}");
    }
    for sys in ["sg", "sg1000"] {
        assert_eq!(new_home(sys).core_key(), Some("genesis_plus_gx"), "{sys}");
        assert_eq!(old_home(sys).core_key(), Some("gearsystem"), "{sys}");
    }
    assert!(!new_home("megacd").required_bios.is_empty());

    // 32X is opt-in slow on Old 3DS.
    assert_eq!((new_home("32x").core_key(), new_home("32x").support), (Some("picodrive"), Support::Recommended));
    assert_eq!((old_home("32x").core_key(), old_home("32x").support), (Some("picodrive"), Support::OptInSlowOnOld3ds));
    assert_eq!((old_home("pico").core_key(), old_home("pico").support), (Some("picodrive"), Support::Recommended));

    // PS1, N64, and Arcade are unsupported on Old 3DS.
    assert_eq!((new_home("psx").mode, new_home("psx").core_key()), (InstallMode::HomeIcon, Some("pcsx_rearmed")));
    assert_eq!((old_home("psx").mode, old_home("psx").support), (InstallMode::Off, Support::UnsupportedOnOld3ds));

    assert_eq!(new_home("n64").mode, InstallMode::Standalone(StandaloneEmu::DaedalusX64));
    assert_eq!((old_home("n64").mode, old_home("n64").support), (InstallMode::Off, Support::UnsupportedOnOld3ds));

    for sys in ["arcade", "fbneo"] {
        assert_eq!((new_home(sys).mode, new_home(sys).core_key()), (InstallMode::RomFolder, Some("fbneo")));
        assert_eq!((old_home(sys).mode, old_home(sys).support), (InstallMode::Off, Support::UnsupportedOnOld3ds));
    }

    // Handheld and Atari defaults.
    for (sys, core) in [
        ("ngp", "mednafen_ngp"),
        ("ngpc", "mednafen_ngp"),
        ("ws", "mednafen_wswan"),
        ("wsc", "mednafen_wswan"),
        ("a2600", "stella2014"),
        ("a26", "stella2014"),
        ("a7800", "prosystem"),
        ("a78", "prosystem"),
        ("lynx", "handy"),
        ("pokemini", "pokemini"),
        ("min", "pokemini"),
    ] {
        assert_eq!((new_home(sys).mode, new_home(sys).core_key()), (InstallMode::HomeIcon, Some(core)), "{sys}");
        assert_eq!((old_home(sys).mode, old_home(sys).core_key()), (InstallMode::HomeIcon, Some(core)), "{sys}");
    }

    assert_eq!(default_plan("unknown", ConsoleModel::New3ds, GlobalDefault::HomeIcon), None);
}

#[test]
fn global_mode_applies_to_retroarch_defaults_but_preserves_hardware_standalones() {
    for global in [GlobalDefault::RomFolder, GlobalDefault::SharedCoreIcon] {
        // RetroArch-backed systems follow global default.
        let gb = default_plan("gb", ConsoleModel::Old3ds, global).unwrap();
        assert_eq!((gb.mode, gb.core_key()), (global.install_mode(), Some("gambatte")));
        let nes = default_plan("nes", ConsoleModel::Old3ds, global).unwrap();
        assert_eq!((nes.mode, nes.core_key()), (global.install_mode(), Some("quicknes")));
        let snes_new = default_plan("snes", ConsoleModel::New3ds, global).unwrap();
        assert_eq!((snes_new.mode, snes_new.core_key()), (global.install_mode(), Some("snes9x2010")));

        // Hardware-specific standalone defaults stay standalone.
        assert_eq!(
            default_plan("vb", ConsoleModel::New3ds, global).unwrap().mode,
            InstallMode::Standalone(StandaloneEmu::RedViper)
        );
        assert_eq!(
            default_plan("vb", ConsoleModel::Old3ds, global).unwrap().mode,
            InstallMode::Standalone(StandaloneEmu::RedViper)
        );
        assert_eq!(
            default_plan("snes", ConsoleModel::Old3ds, global).unwrap().mode,
            InstallMode::Standalone(StandaloneEmu::Snes9x3ds)
        );
        assert_eq!(
            default_plan("pce", ConsoleModel::Old3ds, global).unwrap().mode,
            InstallMode::Standalone(StandaloneEmu::TemperPce)
        );
        assert_eq!(
            default_plan("n64", ConsoleModel::New3ds, global).unwrap().mode,
            InstallMode::Standalone(StandaloneEmu::DaedalusX64)
        );

        // Arcade defaults to RomFolder on New 3DS.
        assert_eq!(default_plan("arcade", ConsoleModel::New3ds, global).unwrap().mode, InstallMode::RomFolder);
    }
}

#[test]
fn every_retroarch_table_system_has_a_default_plan() {
    for system in System::ALL {
        for model in [ConsoleModel::New3ds, ConsoleModel::Old3ds] {
            let plan = default_plan(system.key(), model, GlobalDefault::HomeIcon).unwrap();
            if let Some(core) = plan.core_key() {
                assert!(
                    system.cores().iter().any(|entry| entry.key == core),
                    "{} on {model:?} chose {core} outside systems.tsv",
                    system.key()
                );
            }
        }
    }
    assert_eq!(ConsoleModel::from_is_new(false), ConsoleModel::Old3ds);
    assert_eq!(ConsoleModel::from_is_new(true), ConsoleModel::New3ds);
    assert_eq!(fallback_retroarch_core("snes", ConsoleModel::Old3ds), Some("snes9x2005"));
    assert_eq!(fallback_retroarch_core("sg", ConsoleModel::Old3ds), Some("gearsystem"));
    assert_eq!(fallback_retroarch_core("vb", ConsoleModel::New3ds), Some("mednafen_vb"));
    assert_eq!(fallback_retroarch_core("n64", ConsoleModel::New3ds), None);
}

#[test]
fn old_3ds_core_tiers_and_standalone_systems_stay_consistent() {
    for core in ["snes9x2010", "snes9x2005_plus", "snes9x", "pcsx_rearmed", "fbneo", "unknown_heavy_core"] {
        assert_eq!(core_old3ds_tier(core), Old3dsTier::NewOnly, "{core}");
        assert!(!is_core_allowed(core, ConsoleModel::Old3ds), "{core}");
        assert!(is_core_allowed(core, ConsoleModel::New3ds), "{core}");
    }
    assert_eq!(core_old3ds_tier("snes9x2005"), Old3dsTier::Slow);
    assert!(is_core_allowed("snes9x2005", ConsoleModel::Old3ds));
    assert_eq!(core_old3ds_tier("picodrive"), Old3dsTier::Good);
    for system in System::ALL {
        for core in system.cores() {
            let new_only = matches!(core.key, "snes9x2010" | "snes9x2005_plus" | "snes9x");
            assert_eq!(is_core_allowed(core.key, ConsoleModel::Old3ds), !new_only, "{}", core.key);
        }
    }

    assert_eq!(standalones_for("md"), &[StandaloneEmu::PicoDrive3ds]);
    assert_eq!(standalones_for("sms"), &[]);
    assert_eq!(standalones_for("gg"), &[]);
    assert_eq!(standalones_for("nes"), &[StandaloneEmu::VirtuaNes]);
    assert_eq!(standalones_for("fds"), &[]);
    assert_eq!(standalones_for("gb"), &[StandaloneEmu::GameYob, StandaloneEmu::Mgba]);
    assert_eq!(standalones_for("gbc"), &[StandaloneEmu::GameYob, StandaloneEmu::Mgba]);
}
