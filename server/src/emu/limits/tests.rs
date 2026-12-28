use std::sync::Arc;

use super::*;
use crate::homebrew::known::TWILIGHT_TITLE;
use crate::platform::Starts;
use crate::title_id;

const GAME_BASE: u64 = 0x0004_0000_0001_0000;
const DEMO_BASE: u64 = 0x0004_0002_0001_0000;
const UPDATE_BASE: u64 = 0x0004_000E_0001_0000;
const DLC_BASE: u64 = 0x0004_008C_0001_0000;
const DSIWARE_BASE: u64 = 0x0004_8004_0001_0000;
const PLAZA_EU: u64 = 0x0004_0010_0002_1800;
const SYSTEM_APP_UNLISTED: u64 = 0x0004_0010_0002_1000;
const DS_SYSTEM: u64 = 0x0004_8005_0000_3000;
const GAMBATTE_CORE: u64 = 0x0004_0000_0BAC_0100;
const RETROARCH_APP: u64 = 0x0004_0000_0BAC_0000;
const SNES9X_STANDALONE: u64 = 0x0004_0000_0038_4900;

fn game_id(index: u64) -> u64 {
    GAME_BASE + (index << 8)
}

fn title(id: u64, media: Media) -> Title {
    Title { id, media: Some(media), ..Title::default() }
}

fn forwarder(id: u64, media: Media, path: &str, is_there: Option<bool>) -> Title {
    Title {
        id,
        media: Some(media),
        starts: Some(Arc::new(Starts { path: path.into(), is_there, ..Starts::default() })),
        ..Title::default()
    }
}

#[test]
fn counts_distinct_base_home_and_dsiware_titles_accurately() {
    let titles = vec![
        title(game_id(0), Media::Sd),
        title(game_id(0), Media::Sd),
        title(DEMO_BASE, Media::Sd),
        title(UPDATE_BASE, Media::Sd),
        title(DLC_BASE, Media::Sd),
        title(game_id(1), Media::GameCard),
        title(DSIWARE_BASE, Media::Nand),
        title(DSIWARE_BASE + 1, Media::Sd),
        title(DS_SYSTEM, Media::Nand),
        title(0x0004_0000_0000_0002, Media::Nand),
        title(PLAZA_EU, Media::Nand),
        title(SYSTEM_APP_UNLISTED, Media::Nand),
    ];

    // SD games and demos count toward 300; DSiWare toward 40.
    let incoming = [
        Incoming::Title(game_id(0)),
        Incoming::Title(game_id(2)),
        Incoming::Title(game_id(2)),
        Incoming::Title(UPDATE_BASE + (2 << 8)),
        Incoming::Title(DLC_BASE + (2 << 8)),
        Incoming::Title(DSIWARE_BASE),
        Incoming::Title(DSIWARE_BASE + 2),
        Incoming::RomFolder,
        Incoming::Ticket,
    ];
    let result = budget(&titles, &incoming);
    assert_eq!((result.home.now, result.home.after), (2, 3));
    assert_eq!((result.dsiware.now, result.dsiware.after), (1, 2));
    assert_eq!((result.level_now(), result.level_after()), (Level::Normal, Level::Normal));
    assert!(!result.needs_warning());
    assert!(!result.needs_offload_hint());

    // ROM-folder installs and updates add zero slots.
    let rom_only = budget(&titles, &[Incoming::RomFolder, Incoming::Ticket, Incoming::Title(UPDATE_BASE + (9 << 8))]);
    assert_eq!((rom_only.home.now, rom_only.home.after), (2, 2));
    assert_eq!((rom_only.dsiware.now, rom_only.dsiware.after), (1, 1));
}

#[test]
fn separates_sd_home_pool_from_nand_dsiware_and_system_apps() {
    let mut titles: Vec<Title> = (0..270).map(|n| title(game_id(n), Media::Sd)).collect();
    titles.extend((0..30).map(|n| title(DSIWARE_BASE + n, Media::Nand)));
    titles.push(title(PLAZA_EU, Media::Nand));

    let result = budget_for_ids(&titles, &[DSIWARE_BASE + 30]);
    assert_eq!((result.home.now, result.home.after), (270, 270));
    assert_eq!((result.dsiware.now, result.dsiware.after), (30, 31));
    assert_eq!((result.home.now_level(), result.home.after_level()), (Level::Normal, Level::Normal));
    assert!(!result.needs_warning());
    assert!(!result.needs_offload_hint());
    assert!(is_home_base_id(game_id(0)));
    assert!(is_home_base_id(DEMO_BASE));
    assert!(!is_home_base_id(DSIWARE_BASE));
    assert!(!is_home_base_id(PLAZA_EU));
}

#[test]
fn needs_offload_hint_reflects_incoming_after_levels() {
    let sd_280: Vec<Title> = (0..280).map(|n| title(game_id(n), Media::Sd)).collect();
    let idle = budget(&sd_280, &[]);
    assert!(!idle.needs_offload_hint());

    let crossing_near: Vec<u64> = (280..290).map(game_id).collect();
    let near = budget_for_ids(&sd_280, &crossing_near);
    assert_eq!((near.home.now, near.home.after), (280, 290));
    assert!(!near.needs_warning());
    assert!(near.needs_offload_hint());

    let crossing_over: Vec<u64> = (280..305).map(game_id).collect();
    let over = budget_for_ids(&sd_280, &crossing_over);
    assert_eq!((over.home.now, over.home.after), (280, 305));
    assert!(over.needs_warning());
    assert!(over.needs_offload_hint());

    let dsi_25: Vec<Title> = (0..25).map(|n| title(DSIWARE_BASE + n, Media::Nand)).collect();
    let dsi_over: Vec<u64> = (25..45).map(|n| DSIWARE_BASE + n).collect();
    let result = budget_for_ids(&dsi_25, &dsi_over);
    assert_eq!((result.dsiware.now, result.dsiware.after), (25, 45));
    assert!(result.needs_warning());
    assert!(result.needs_offload_hint());
}

#[test]
fn threshold_levels_trigger_at_exact_near_full_and_over_bounds() {
    assert_eq!(level_of(289, HOME_MENU_NEAR, HOME_MENU_LIMIT), Level::Normal);
    assert_eq!(level_of(290, HOME_MENU_NEAR, HOME_MENU_LIMIT), Level::Near);
    assert_eq!(level_of(299, HOME_MENU_NEAR, HOME_MENU_LIMIT), Level::Near);
    assert_eq!(level_of(300, HOME_MENU_NEAR, HOME_MENU_LIMIT), Level::Full);
    assert_eq!(level_of(301, HOME_MENU_NEAR, HOME_MENU_LIMIT), Level::Over);

    assert_eq!(level_of(35, DSIWARE_NEAR, DSIWARE_LIMIT), Level::Normal);
    assert_eq!(level_of(36, DSIWARE_NEAR, DSIWARE_LIMIT), Level::Near);
    assert_eq!(level_of(40, DSIWARE_NEAR, DSIWARE_LIMIT), Level::Full);
    assert_eq!(level_of(41, DSIWARE_NEAR, DSIWARE_LIMIT), Level::Over);

    let dsiware_39: Vec<Title> = (0..39).map(|n| title(DSIWARE_BASE + n, Media::Nand)).collect();
    let near = budget_for_ids(&dsiware_39, &[DSIWARE_BASE + 39]);
    assert_eq!((near.dsiware.now, near.dsiware.after), (39, 40));
    assert_eq!((near.dsiware.now_level(), near.dsiware.after_level()), (Level::Near, Level::Full));
    assert!(!near.needs_warning());
    assert!(near.needs_offload_hint());

    let over = budget_for_ids(&dsiware_39, &[DSIWARE_BASE + 39, DSIWARE_BASE + 40]);
    assert_eq!((over.dsiware.now, over.dsiware.after), (39, 41));
    assert_eq!(over.dsiware.after_level(), Level::Over);
    assert!(over.needs_warning());

    let home_300: Vec<Title> = (0..300).map(|n| title(game_id(n), Media::Sd)).collect();
    let reinstall = budget_for_ids(&home_300, &[game_id(0)]);
    assert_eq!((reinstall.home.now, reinstall.home.after), (300, 300));
    assert!(!reinstall.needs_warning());

    let home_over = budget_for_ids(&home_300, &[game_id(300)]);
    assert_eq!((home_over.home.now, home_over.home.after), (300, 301));
    assert_eq!(home_over.level_after(), Level::Over);
    assert!(home_over.needs_warning());
}

#[test]
fn offload_filter_accepts_only_verified_rom_outside_icons_and_forwarders() {
    let icon_ok = forwarder(game_id(10), Media::Sd, "/roms/gb/Pebble Quest.gb", Some(true));
    let fwd_sd = forwarder(game_id(11), Media::Sd, "/roms/nes/Lantern Field.nes", Some(true));
    let fwd_dsi = forwarder(DSIWARE_BASE + 10, Media::Nand, "/roms/nds/Harbor Drift.nds", Some(true));
    let icon_missing_rom = forwarder(game_id(12), Media::Sd, "/roms/gb/Gone.gb", Some(false));
    let icon_no_backing = forwarder(game_id(13), Media::Sd, "/roms/gb/Unchecked.gb", Some(true));
    let rom_inside = forwarder(game_id(14), Media::Sd, "/roms/gb/Inside.gb", Some(true));
    let vc_title = title(game_id(15), Media::Sd);
    let retail = title(game_id(16), Media::Sd);
    let system_plaza = forwarder(PLAZA_EU, Media::Nand, "/roms/gb/Fake.gb", Some(true));
    let own_app = forwarder(title_id::OWN, Media::Sd, "/roms/gb/Fake.gb", Some(true));
    let standalone_snes = Title {
        id: SNES9X_STANDALONE,
        media: Some(Media::Sd),
        product: "CTR-P-SNSX".into(),
        starts: icon_ok.starts.clone(),
        ..Title::default()
    };
    let standalone_fork = Title {
        id: SNES9X_STANDALONE,
        media: Some(Media::Sd),
        product: "CTR-P-FORK".into(),
        starts: icon_ok.starts.clone(),
        ..Title::default()
    };
    let bad_root = forwarder(game_id(18), Media::Sd, "/", Some(true));
    let bad_traversal = forwarder(game_id(19), Media::Sd, "/../escape.gb", Some(true));
    let bad_spaces = forwarder(game_id(20), Media::Sd, "   ", Some(true));
    let bad_relative = forwarder(game_id(21), Media::Sd, "roms/gb/Rel.gb", Some(true));
    let bad_dir = forwarder(game_id(22), Media::Sd, "/roms/gb/", Some(true));
    let bad_dot = forwarder(game_id(23), Media::Sd, "/roms/gb/.", Some(true));
    let dup_z = forwarder(game_id(10), Media::Sd, "/roms/gb/Zebra.gb", Some(true));
    let dup_a = forwarder(game_id(10), Media::Sd, "/roms/gb/Apple.gb", Some(true));
    let gambatte = forwarder(GAMBATTE_CORE, Media::Sd, "/roms/gb/Fake.gb", Some(true));
    let retroarch = forwarder(RETROARCH_APP, Media::Sd, "/roms/gb/Fake.gb", Some(true));
    let twilight = forwarder(TWILIGHT_TITLE, Media::Nand, "/roms/nds/Fake.nds", Some(true));
    let game_card = forwarder(game_id(17), Media::GameCard, "/roms/gb/Card.gb", Some(true));

    let items = [
        Candidate { title: &fwd_sd, packaging: Packaging::RomOutsideForwarder, has_backing_rom: true },
        Candidate { title: &dup_z, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &icon_ok, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &dup_a, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &fwd_dsi, packaging: Packaging::RomOutsideForwarder, has_backing_rom: true },
        Candidate { title: &icon_missing_rom, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &icon_no_backing, packaging: Packaging::RomOutsideIcon, has_backing_rom: false },
        Candidate { title: &rom_inside, packaging: Packaging::RomInside, has_backing_rom: true },
        Candidate { title: &vc_title, packaging: Packaging::VirtualConsole, has_backing_rom: true },
        Candidate { title: &retail, packaging: Packaging::NativeTitle, has_backing_rom: true },
        Candidate { title: &system_plaza, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &own_app, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &standalone_snes, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &standalone_fork, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &bad_root, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &bad_traversal, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &bad_spaces, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &bad_relative, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &bad_dir, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &bad_dot, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &gambatte, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &retroarch, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
        Candidate { title: &twilight, packaging: Packaging::RomOutsideForwarder, has_backing_rom: true },
        Candidate { title: &game_card, packaging: Packaging::RomOutsideIcon, has_backing_rom: true },
    ];

    let eligible = offload_candidates(&items);
    assert_eq!(
        eligible,
        vec![
            OffloadCandidate {
                title_id: DSIWARE_BASE + 10,
                media: Media::Nand,
                rom_path: "/roms/nds/Harbor Drift.nds",
                frees_dsiware: true,
            },
            OffloadCandidate {
                title_id: game_id(10),
                media: Media::Sd,
                rom_path: "/roms/gb/Apple.gb",
                frees_dsiware: false,
            },
            OffloadCandidate {
                title_id: game_id(11),
                media: Media::Sd,
                rom_path: "/roms/nes/Lantern Field.nes",
                frees_dsiware: false,
            },
        ]
    );
}

#[test]
fn offload_candidates_of_classifies_listed_titles_safely() {
    use crate::platform::{CoreInfo, CoreMode, Runner};

    let own_icon = Title {
        id: game_id(30),
        media: Some(Media::Sd),
        starts: Some(Arc::new(Starts {
            path: "/roms/gb/Pebble Quest.gb".into(),
            is_there: Some(true),
            code: String::new(),
            runner: Runner::Core(CoreInfo { key: "gambatte".into(), version: Some(1), mode: CoreMode::Own }),
        })),
        ..Title::default()
    };
    let shared_fwd = Title {
        id: game_id(31),
        media: Some(Media::Sd),
        starts: Some(Arc::new(Starts {
            path: "/roms/nes/Lantern Field.nes".into(),
            is_there: Some(true),
            code: String::new(),
            runner: Runner::Core(CoreInfo { key: "fceumm".into(), version: Some(1), mode: CoreMode::Shared }),
        })),
        ..Title::default()
    };
    let dsi_fwd = forwarder(DSIWARE_BASE + 5, Media::Nand, "/roms/nds/Harbor Drift.nds", Some(true));
    let unverified = forwarder(game_id(32), Media::Sd, "/roms/gb/Unchecked.gb", None);
    let missing = forwarder(game_id(33), Media::Sd, "/roms/gb/Gone.gb", Some(false));
    let red_viper = Title {
        id: game_id(34),
        media: Some(Media::Sd),
        starts: Some(Arc::new(Starts {
            path: String::new(),
            is_there: None,
            code: String::new(),
            runner: Runner::RedViper,
        })),
        ..Title::default()
    };
    let retail = title(game_id(35), Media::Sd);
    let standalone = title(SNES9X_STANDALONE, Media::Sd);
    let core_app = title(GAMBATTE_CORE, Media::Sd);
    let twilight = title(TWILIGHT_TITLE, Media::Nand);

    assert_eq!(packaging_of(&own_icon), Packaging::RomOutsideIcon);
    assert_eq!(packaging_of(&shared_fwd), Packaging::RomOutsideForwarder);
    assert_eq!(packaging_of(&dsi_fwd), Packaging::RomOutsideForwarder);
    assert_eq!(packaging_of(&red_viper), Packaging::RomInside);
    assert_eq!(packaging_of(&retail), Packaging::NativeTitle);
    assert_eq!(packaging_of(&standalone), Packaging::EmulatorApp);
    assert_eq!(packaging_of(&core_app), Packaging::EmulatorApp);

    let listed =
        [own_icon, shared_fwd, dsi_fwd, unverified, missing, red_viper, retail, standalone, core_app, twilight];
    let eligible = offload_candidates_of(&listed);
    assert_eq!(
        eligible,
        vec![
            OffloadCandidate {
                title_id: DSIWARE_BASE + 5,
                media: Media::Nand,
                rom_path: "/roms/nds/Harbor Drift.nds",
                frees_dsiware: true,
            },
            OffloadCandidate {
                title_id: game_id(30),
                media: Media::Sd,
                rom_path: "/roms/gb/Pebble Quest.gb",
                frees_dsiware: false,
            },
            OffloadCandidate {
                title_id: game_id(31),
                media: Media::Sd,
                rom_path: "/roms/nes/Lantern Field.nes",
                frees_dsiware: false,
            },
        ]
    );
}
