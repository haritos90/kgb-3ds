use super::*;
use crate::emu::{ConsoleModel, GlobalDefault, default_plan};

fn title(id: u64, media: Media, product: &str) -> Title {
    Title { id, media: Some(media), product: product.into(), ..Title::default() }
}

#[test]
fn detects_standalone_emulators_deterministically_with_product_checks() {
    let titles = vec![
        title(0x0004_0000_0DAE_D300, Media::Sd, ""),
        title(0x0004_0000_0038_4900, Media::Sd, "CTR-P-SNSX"),
        title(0x0004_0000_0FE7_CB00, Media::Sd, "CTR-P-R3DD"),
        title(0x0004_0000_001A_1E00, Media::Sd, ""),
        title(0x0004_0000_00D7_2100, Media::Sd, "CTR-P-MGBA"),
        title(0x0004_0000_0038_4A00, Media::Sd, "CTR-P-WRONG"),
        title(0x0004_0000_0038_4B00, Media::GameCard, "CTR-P-TPCE"),
        title(0x0004_0000_0019_2700, Media::Sd, ""),
    ];

    let detected = detect_standalone(&titles);
    assert_eq!(
        detected,
        vec![
            Detected { emu: StandaloneEmu::RedViper, title_id: 0x0004_0000_0FE7_CB00, media: Media::Sd },
            Detected { emu: StandaloneEmu::Snes9x3ds, title_id: 0x0004_0000_0038_4900, media: Media::Sd },
            Detected { emu: StandaloneEmu::GameYob, title_id: 0x0004_0000_0019_2700, media: Media::Sd },
            Detected { emu: StandaloneEmu::Mgba, title_id: 0x0004_0000_00D7_2100, media: Media::Sd },
            Detected { emu: StandaloneEmu::DaedalusX64, title_id: 0x0004_0000_0DAE_D300, media: Media::Sd },
        ]
    );

    // Reversed input still produces identical deterministic output.
    let mut reversed = titles.clone();
    reversed.reverse();
    assert_eq!(detect_standalone(&reversed), detected);

    // Unread product code matches; conflicting code is rejected.
    assert_eq!(identify(&title(0x0004_0000_0038_4A00, Media::Sd, "")), Some(StandaloneEmu::VirtuaNes));
    assert_eq!(identify(&title(0x0004_0000_0038_4A00, Media::Sd, "CTR-P-WRONG")), None);
    assert_eq!(identify(&title(0x0004_0000_0038_4B00, Media::GameCard, "CTR-P-TPCE")), None);
}

#[test]
fn computes_verified_save_paths_for_retroarch_and_standalone_targets() {
    assert_eq!(
        save_path_for("/roms/gb/Pebble Quest.gb", &SaveTarget::RetroArch("gambatte")).as_deref(),
        Some("/retroarch/cores/savefiles/Gambatte/Pebble Quest.srm")
    );
    assert_eq!(
        save_path_for("/roms/md/Copper Ridge.md", &SaveTarget::RetroArch("genesis_plus_gx")).as_deref(),
        Some("/retroarch/cores/savefiles/Genesis Plus GX/Copper Ridge.srm")
    );
    assert_eq!(
        save_path_for("/roms/snes/Cinder Run.sfc", &SaveTarget::Standalone(StandaloneEmu::Snes9x3ds)).as_deref(),
        Some("/3ds/snes9x_3ds/saves/Cinder Run.srm")
    );
    assert_eq!(
        save_path_for("/roms/vb/Harbor Drift.vb", &SaveTarget::StandaloneForwarder(StandaloneEmu::RedViper)).as_deref(),
        Some("/red-viper/saves/Harbor Drift.ram")
    );
    assert_eq!(
        save_path_for("/roms/vb/Harbor Drift.vb", &SaveTarget::Standalone(StandaloneEmu::RedViper)).as_deref(),
        Some("/roms/vb/Harbor Drift.ram")
    );
    assert_eq!(
        save_path_for("/roms/nes/Lantern Field.nes", &SaveTarget::Standalone(StandaloneEmu::VirtuaNes)).as_deref(),
        Some("/roms/nes/Lantern Field.sav")
    );
    assert_eq!(
        save_path_for("/roms/pce/Moss Peak.pce", &SaveTarget::Standalone(StandaloneEmu::TemperPce)).as_deref(),
        Some("/roms/pce/Moss Peak.sav")
    );
    assert_eq!(
        save_path_for("/roms/md/Copper Ridge.md", &SaveTarget::Standalone(StandaloneEmu::PicoDrive3ds)).as_deref(),
        Some("/roms/md/Copper Ridge.sram")
    );
    assert_eq!(
        save_path_for("/roms/gb/Pebble Quest.gb", &SaveTarget::Standalone(StandaloneEmu::GameYob)).as_deref(),
        Some("/roms/gb/Pebble Quest.sav")
    );
    assert_eq!(
        save_path_for("/roms/gba/Bramble Way.gba", &SaveTarget::Standalone(StandaloneEmu::Mgba)).as_deref(),
        Some("/roms/gba/Bramble Way.sav")
    );
    assert_eq!(
        save_path_for("/roms/gba/Bramble Way.gba", &SaveTarget::StandaloneForwarder(StandaloneEmu::Mgba)).as_deref(),
        Some("/mGBA/forwarders/Bramble Way.sav")
    );

    // Dynamic, arcade, non-saving cores, FDS, and bad paths return None.
    assert_eq!(save_path_for("/roms/n64/Hollow Vale.z64", &SaveTarget::Standalone(StandaloneEmu::DaedalusX64)), None);
    assert_eq!(save_path_for("/roms/arcade/pebble.zip", &SaveTarget::RetroArch("fbneo")), None);
    for core in ["stella2014", "stella", "handy", "bluemsx"] {
        assert_eq!(save_path_for("/roms/a26/Pebble.bin", &SaveTarget::RetroArch(core)), None, "{core}");
    }
    assert_eq!(save_path_for("/roms/nes/Disk.fds", &SaveTarget::Standalone(StandaloneEmu::VirtuaNes)), None);
    assert_eq!(save_path_for("/roms/nes/Disk.FDS", &SaveTarget::Standalone(StandaloneEmu::VirtuaNes)), None);
    assert_eq!(save_path_for("/roms/gb/Pebble Quest.gb", &SaveTarget::VirtualConsole), None);
    assert_eq!(save_path_for("/roms/gb/Pebble Quest.gb", &SaveTarget::Internal), None);
    assert_eq!(save_path_for("/roms/gb/Pebble Quest.gb", &SaveTarget::Unknown), None);
    assert_eq!(
        save_path_for("/roms/snes/Cinder Run.sfc", &SaveTarget::StandaloneForwarder(StandaloneEmu::Snes9x3ds)),
        None
    );
    assert_eq!(save_path_for("/../bad.gb", &SaveTarget::RetroArch("gambatte")), None);
    assert_eq!(save_path_for("/", &SaveTarget::RetroArch("gambatte")), None);

    // Synthesized save names exceeding 255 UTF-16 units return None.
    let long_md = format!("/roms/md/{}.md", "a".repeat(252));
    assert_eq!(save_path_for(&long_md, &SaveTarget::Standalone(StandaloneEmu::PicoDrive3ds)), None);
    assert_eq!(save_path_for(&long_md, &SaveTarget::RetroArch("genesis_plus_gx")), None);
    let max_ok = format!("/roms/md/{}.md", "a".repeat(250));
    assert!(save_path_for(&max_ok, &SaveTarget::Standalone(StandaloneEmu::PicoDrive3ds)).is_some());

    // Plan helper bridges policy plans to save paths.
    let plan = default_plan("snes", ConsoleModel::Old3ds, GlobalDefault::HomeIcon).unwrap();
    assert_eq!(
        save_path_for("/roms/snes/Cinder Run.sfc", &SaveTarget::from_plan(&plan)).as_deref(),
        Some("/3ds/snes9x_3ds/saves/Cinder Run.srm")
    );
}

#[test]
fn save_migration_allows_only_verified_raw_sram_pairs() {
    let snes_ra = SaveTarget::RetroArch("snes9x2010");
    let snes_ra_old = SaveTarget::RetroArch("snes9x2005");
    let snes_standalone = SaveTarget::Standalone(StandaloneEmu::Snes9x3ds);
    assert!(can_migrate_save(&snes_ra, &snes_standalone));
    assert!(can_migrate_save(&snes_standalone, &snes_ra));
    assert!(can_migrate_save(&snes_ra, &snes_ra_old));

    let gambatte = SaveTarget::RetroArch("gambatte");
    let gameyob = SaveTarget::Standalone(StandaloneEmu::GameYob);
    assert!(!can_migrate_save(&gambatte, &gameyob));
    assert!(!can_migrate_save(&gameyob, &gambatte));
    assert!(!can_migrate_save(&SaveTarget::RetroArch("gearboy"), &gameyob));
    assert!(can_migrate_save(&gameyob, &gameyob));

    let fceumm = SaveTarget::RetroArch("fceumm");
    let quicknes = SaveTarget::RetroArch("quicknes");
    let virtuanes = SaveTarget::Standalone(StandaloneEmu::VirtuaNes);
    assert!(can_migrate_save(&fceumm, &quicknes));
    assert!(!can_migrate_save(&fceumm, &virtuanes));
    assert!(can_migrate_save(&virtuanes, &virtuanes));
    assert!(can_migrate_save_for("/roms/nes/Lantern Field.nes", &fceumm, &virtuanes));
    assert!(can_migrate_save_for("/roms/nes/Lantern Field.nes", &virtuanes, &quicknes));
    assert!(!can_migrate_save_for("/roms/nes/Disk.fds", &fceumm, &virtuanes));
    assert!(!can_migrate_save_for("/roms/nes/Disk.fds", &virtuanes, &virtuanes));

    // Cores with libretro_saves = "false" never report migratable SRAM.
    assert!(!can_migrate_save(&SaveTarget::RetroArch("stella2014"), &SaveTarget::RetroArch("stella")));
    assert!(!can_migrate_save(&SaveTarget::RetroArch("stella2014"), &SaveTarget::RetroArch("stella2014")));
    assert!(!can_migrate_save(&SaveTarget::RetroArch("handy"), &SaveTarget::RetroArch("handy")));
    assert!(!can_migrate_save(&SaveTarget::RetroArch("bluemsx"), &SaveTarget::RetroArch("bluemsx")));

    let rv_sd = SaveTarget::Standalone(StandaloneEmu::RedViper);
    let rv_fwd = SaveTarget::StandaloneForwarder(StandaloneEmu::RedViper);
    assert!(can_migrate_save(&rv_sd, &rv_fwd));
    assert!(!can_migrate_save(&rv_sd, &SaveTarget::RetroArch("mednafen_vb")));

    let mgba_sd = SaveTarget::Standalone(StandaloneEmu::Mgba);
    let mgba_fwd = SaveTarget::StandaloneForwarder(StandaloneEmu::Mgba);
    let mgba_ra = SaveTarget::RetroArch("mgba");
    assert!(can_migrate_save(&mgba_sd, &mgba_fwd));
    assert!(can_migrate_save(&mgba_sd, &mgba_ra));
    assert!(!can_migrate_save(&mgba_sd, &gambatte));

    // Unverified cross-emulator pairs, VC, internal, and unknown are rejected.
    assert!(!can_migrate_save(
        &SaveTarget::RetroArch("picodrive"),
        &SaveTarget::Standalone(StandaloneEmu::PicoDrive3ds)
    ));
    assert!(!can_migrate_save(
        &SaveTarget::RetroArch("genesis_plus_gx"),
        &SaveTarget::Standalone(StandaloneEmu::PicoDrive3ds)
    ));
    assert!(!can_migrate_save(
        &SaveTarget::RetroArch("mednafen_pce_fast"),
        &SaveTarget::Standalone(StandaloneEmu::TemperPce)
    ));
    assert!(!can_migrate_save(&gambatte, &snes_ra));
    assert!(!can_migrate_save(&SaveTarget::VirtualConsole, &gambatte));
    assert!(!can_migrate_save(&SaveTarget::VirtualConsole, &SaveTarget::VirtualConsole));
    assert!(!can_migrate_save(&SaveTarget::Internal, &SaveTarget::Internal));
    assert!(!can_migrate_save(&SaveTarget::Unknown, &SaveTarget::Unknown));
    assert!(!can_migrate_save(
        &SaveTarget::Standalone(StandaloneEmu::DaedalusX64),
        &SaveTarget::Standalone(StandaloneEmu::DaedalusX64)
    ));
    assert!(!can_migrate_save(&SaveTarget::RetroArch("fbneo"), &SaveTarget::RetroArch("fbneo")));
}
