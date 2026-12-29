use std::fmt::Write;
use std::path::PathBuf;

use super::*;
use crate::host::HostFs;
use crate::platform::PARAMETER_BYTES;
use crate::title_id::{self, GAME};

const STAR_QUEST: &str = "/roms/nes/Star Quest.nes";
const FCEUMM: u64 = 0x0004_0000_0BAC_0300;
const NESTOPIA: u64 = 0x0004_0000_0BAC_0400;
const QUICKNES: u64 = 0x0004_0000_0BAC_0F00;

/// A card holding `files`.
fn card(name: &str, files: &[&str]) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/retroarch-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    for path in files {
        let path = root.join(path.trim_start_matches('/'));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"NES\x1a").unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    HostFs::new(&root).unwrap()
}

fn title(id: u64, product: &str) -> Title {
    Title { id, media: Some(Media::Sd), product: product.into(), ..Title::default() }
}

/// What a jump would hand over, as hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

#[test]
fn the_parameter_names_retroarch_then_the_game_behind_the_fixed_bytes() {
    let handoff = handoff(STAR_QUEST).unwrap();
    let mut expected = vec![2, 0, 0, 0];
    expected.extend(b"sdmc:/retroarch/retroarch.3dsx\0sdmc:/roms/nes/Star Quest.nes\0");
    assert_eq!(handoff.parameter, expected);
    assert_eq!(hex(&handoff.hmac), "1d78ffb9c5bc78b7ac291d3e16d0cf53ef125883b69e2f7947f93561eb50d767");
}

#[test]
fn the_longest_path_fits_and_one_byte_more_is_refused() {
    let folder = "/roms/nes/";
    let longest = format!("{folder}{}.nes", "a".repeat(ARGUMENT_MAX_BYTES - DRIVE.len() - folder.len() - 4));
    assert_eq!(DRIVE.len() + longest.len(), ARGUMENT_MAX_BYTES);
    let parameter = handoff(&longest).unwrap().parameter;
    assert!(parameter.len() <= PARAMETER_BYTES, "{} bytes", parameter.len());
    assert_eq!(handoff(&longest.replacen("/a", "/aa", 1)), Err(Failure::CorePathTooLong));
    // Letters beyond ASCII take their UTF-8 bytes.
    let wide = format!("{folder}{}.nes", "é".repeat((ARGUMENT_MAX_BYTES - DRIVE.len() - folder.len() - 4) / 2));
    assert!(handoff(&wide).is_ok());
    assert_eq!(handoff(&format!("{wide}x")), Err(Failure::CorePathTooLong));
}

#[test]
fn a_game_fits_while_511_bytes_with_its_drive() {
    let named = |bytes: usize| format!("/roms/nes/{}.nes", "a".repeat(bytes - "sdmc:/roms/nes/.nes".len()));
    for (bytes, fits) in [(510, true), (511, true), (512, false)] {
        let game = named(bytes);
        assert_eq!(format!("sdmc:{game}").len(), bytes);
        assert_eq!(handoff(&game).is_ok(), fits, "{bytes} bytes");
    }
}

#[test]
fn paths_retroarch_reads_as_archives_are_refused() {
    let refused = [
        "Hack.zip#1.nes",
        "Pack.ZIP#x.sfc",
        "Set.7Z#a.gb",
        "App.apk#b.gbc",
        "Big.zst#c.nes",
        "Old.RaR#d.nes",
        "Tar.bz2#e.nes",
        "Pack.zip#1/Game.nes",
        "Odd:Name.nes",
    ];
    for name in refused {
        assert_eq!(handoff(&format!("/roms/nes/{name}")), Err(Failure::CorePathUnreadable), "{name}");
    }
    // Only the marks themselves count.
    for name in ["Game.zip.nes", "#1 Hit.nes", "Box.tar#1.nes", "Gap.zip #2.nes", "Pack.zip/#3.nes", "ポ.nes"] {
        assert!(handoff(&format!("/roms/nes/{name}")).is_ok(), "{name}");
    }
}

#[test]
fn endings_name_the_system_and_a_shared_one_needs_its_folder() {
    assert_eq!(System::of(STAR_QUEST), Some(System::Nes));
    assert_eq!(System::of("/Games/Racer.SFC"), Some(System::Snes));
    assert_eq!(System::of("/roms/gb/Pocket.gbc"), Some(System::Gbc));
    // Markdown shares `.md`: only Mega Drive's folder makes games.
    assert_eq!(System::of("/roms/gen/Racer.md"), Some(System::Md));
    assert_eq!(System::of("/ROMS/Gen/Sub/Racer.MD"), Some(System::Md));
    assert_eq!(System::of("/3ds/App/README.md"), None);
    assert_eq!(System::of("/roms/nds/Kart.nds"), None);
    assert_eq!(System::of("/roms/nes/Archive.zip"), None);
}

#[test]
fn an_ending_systems_share_is_its_folders_and_nothing_elsewhere() {
    let cases = [
        ("/roms/a26/Pitfall.bin", Some(System::A26)),
        ("/roms/gen/Racer.BIN", Some(System::Md)),
        ("/roms/vb/Sub/Red Alarm.bin", Some(System::Vb)),
        ("/roms/sg/Hero.rom", Some(System::Sg)),
        ("/roms/gg/Hero.rom", Some(System::Gg)),
        ("/Games/Pitfall.bin", None),
        ("/roms/nes/Data.bin", None),
        ("/roms/gb/Data.rom", None),
    ];
    for (path, system) in cases {
        assert_eq!(System::of(path), system, "{path}");
    }
}

#[test]
fn a_dmg_file_is_a_game_boy_game_only_in_its_folder() {
    assert_eq!(System::of("/roms/gb/Pocket.dmg"), Some(System::Gb));
    assert_eq!(System::of("/ROMS/GB/Sub/Pocket.DMG"), Some(System::Gb));
    for path in ["/Pocket.dmg", "/Downloads/Setup.dmg", "/roms/nes/Pocket.dmg", "/roms/gbc/Pocket.dmg"] {
        assert_eq!(System::of(path), None, "{path}");
    }
}

#[test]
fn discs_sets_of_discs_and_archives_name_no_system() {
    for path in ["/x.cue", "/x.iso", "/x.chd", "/x.ccd", "/x.toc", "/x.m3u", "/x.zip", "/x.7z"] {
        assert_eq!(System::of(path), None, "{path}");
    }
}

#[test]
fn endings_of_systems_not_in_the_table_name_none() {
    for path in
        ["/x.32x", "/x.pco", "/x.col", "/x.mv", "/x.gba", "/x.mx1", "/x.mx2", "/x.ri", "/x.dsk", "/x.cas", "/x.sf"]
    {
        assert_eq!(System::of(path), None, "{path}");
    }
}

#[test]
fn a_music_file_names_no_system() {
    assert_eq!(System::of("/roms/nes/Theme.nsf"), None);
}

#[test]
fn endings_no_source_here_says_the_contents_of_name_none() {
    for path in ["/x.mdx", "/x.68k", "/x.sgd", "/x.bms", "/x.sc", "/x.cdf"] {
        assert_eq!(System::of(path), None, "{path}");
    }
}

#[test]
fn each_system_takes_what_its_cores_accept() {
    use System::{Gb, Gbc, Md, Nes, Ngp, Snes, Vb, Ws};
    let named = [
        ("/Disk.fds", Nes),
        ("/Cart.unif", Nes),
        ("/Copy.swc", Snes),
        ("/Sat.bs", Snes),
        ("/Turbo.st", Snes),
        ("/Copy.smd", Md),
        ("/Super.sgb", Gb),
        ("/Color.cgb", Gbc),
        ("/Red.vboy", Vb),
        ("/Pocket.ngpc", Ngp),
        ("/Swan.pcv2", Ws),
    ];
    for (path, system) in named {
        assert_eq!(System::of(path), Some(system), "{path}");
    }
}

#[test]
fn each_system_lists_every_3ds_core_whose_info_names_it() {
    let sega = ["genesis_plus_gx", "picodrive", "smsplus", "gearsystem", "genesis_plus_gx_wide"];
    let boy = ["gambatte", "gearboy", "tgbdual", "mgba", "doublecherrygb"];
    let expected: [(System, &[&str]); 15] = [
        (System::Nes, &["fceumm", "nestopia", "quicknes"]),
        (System::Snes, &["snes9x2010", "snes9x2005_plus", "snes9x2005", "snes9x2002", "snes9x"]),
        (System::Md, &["genesis_plus_gx", "picodrive", "genesis_plus_gx_wide"]),
        (System::Sms, &sega),
        (System::Gg, &["genesis_plus_gx", "smsplus", "gearsystem", "picodrive", "genesis_plus_gx_wide"]),
        (System::Sg, &["genesis_plus_gx", "gearsystem", "genesis_plus_gx_wide", "bluemsx"]),
        (System::Gb, &boy),
        (System::Gbc, &boy),
        (System::Pce, &["mednafen_pce_fast"]),
        (System::Vb, &["mednafen_vb"]),
        (System::Ngp, &["mednafen_ngp", "race"]),
        (System::Ws, &["mednafen_wswan"]),
        (System::A26, &["stella2014", "stella"]),
        (System::A78, &["prosystem"]),
        (System::Min, &["pokemini"]),
    ];
    for (system, keys) in expected {
        assert_eq!(system.cores().iter().map(|core| core.key).collect::<Vec<_>>(), keys, "{}", system.key());
    }
}

/// Each core's name, title ID and product, as built.
const TITLES: [(&str, &str, u64, &str); 28] = [
    ("bluemsx", "blueMSX", 0x0004_0000_0BAC_9A00, "RARCH-BLUEMSX"),
    ("doublecherrygb", "DoubleCherryGB", 0x0004_0000_0BAC_E800, "RARCH-DCGB"),
    ("fceumm", "FCeumm Libretro", FCEUMM, "RARCH-FCEUMM"),
    ("gambatte", "Gambatte Libretro", 0x0004_0000_0BAC_0100, "RARCH-GAMBATTE"),
    ("gearboy", "Gearboy", 0x0004_0000_0BAC_D400, "RARCH-GEARBOY"),
    ("gearsystem", "gearsystem", 0x0004_0000_0BAC_D600, "RARCH-GEARSYSTEM"),
    ("genesis_plus_gx", "Genesis Plus GX Libretro", 0x0004_0000_0BAC_0600, "RARCH-GENPLUSGX"),
    // The build keeps a product's first 16 letters.
    ("genesis_plus_gx_wide", "Genesis Plus GX Libretro Wide", 0x0004_0000_0BAC_E000, "RARCH-GENPLUSGXW"),
    ("mednafen_ngp", "Mednafen NGP Libretro", 0x0004_0000_0BAC_0A00, "RARCH-M-NGP"),
    ("mednafen_pce_fast", "Mednafen/Beetle PCE FAST", 0x0004_0000_0BAC_1400, "RARCH-M-PCE-FAST"),
    ("mednafen_vb", "Mednafen VB Libretro", 0x0004_0000_0BAC_0900, "RARCH-M-VB"),
    ("mednafen_wswan", "Mednafen wswan Libretro", 0x0004_0000_0BAC_0800, "RARCH-M-WSWAN"),
    ("mgba", "mGBA Libretro", 0x0004_0000_0BAC_0E00, "RARCH-MGBA"),
    ("nestopia", "Nestopia Libretro", NESTOPIA, "RARCH-NESTOPIA"),
    ("picodrive", "Picodrive Libretro", 0x0004_0000_0BAC_0C00, "RARCH-PICODRIVE"),
    ("pokemini", "PokeMini", 0x0004_0000_0BAC_2000, "RARCH-POKEMINI"),
    ("prosystem", "ProSystem Libretro", 0x0004_0000_0BAC_3C00, "RARCH-PROSYSTEM"),
    ("quicknes", "QuickNES Libretro", QUICKNES, "RARCH-QUICKNES"),
    ("race", "RACE", 0x0004_0000_0BAC_9500, "RARCH-RACE"),
    ("smsplus", "SMSplus", 0x0004_0000_0BAC_9700, "RARCH-SMSPLUS"),
    ("snes9x", "Snes9x", 0x0004_0000_0BAC_BA00, "RARCH-SNES9X"),
    ("snes9x2002", "Snes9x 2002", 0x0004_0000_0BAC_1A00, "RARCH-POCKETSNES"),
    ("snes9x2005", "Snes9x 2005", 0x0004_0000_0BAC_0700, "RARCH-CATSFC"),
    ("snes9x2005_plus", "Snes9x 2005 Plus", 0x0004_0000_0BAC_1300, "RARCH-CATSFCPLUS"),
    ("snes9x2010", "Snes9x 2010", 0x0004_0000_0BAC_0D00, "RARCH-SNES9XNEXT"),
    ("stella", "Stella Libretro", 0x0004_0000_0BAC_3D00, "RARCH-STELLA"),
    ("stella2014", "Stella2014 Libretro", 0x0004_0000_0BAC_2C00, "RARCH-STELLA2014"),
    ("tgbdual", "TGB-Dual", 0x0004_0000_0BAC_B800, "RARCH-TGBDUAL"),
];

#[test]
fn every_core_has_the_name_title_id_and_product_retroarch_builds() {
    let core = |core: &Core| (core.key, core.name, core.title_id(), core.product);
    let mut cores: Vec<(&str, &str, u64, &str)> = System::ALL.into_iter().flat_map(System::cores).map(core).collect();
    cores.sort_unstable();
    cores.dedup();
    assert_eq!(cores, TITLES);
    assert!(cores.iter().all(|(_, _, id, _)| title_id::high(*id) == GAME));
    assert_eq!(Core::by_key("gambatte").map(Core::short_name), Some("Gambatte"));
    assert_eq!(Core::by_key("mgba").map(Core::short_name), Some("mGBA"));
    assert_eq!(Core::by_key("snes9x2010").map(Core::short_name), Some("Snes9x 2010"));
    assert_eq!(Core::by_key("snes9x2005_plus").map(Core::short_name), Some("Snes9x 2005+"));
    assert_eq!(Core::by_key("genesis_plus_gx").map(Core::short_name), Some("GenPlus GX"));
    assert_eq!(Core::by_key("genesis_plus_gx_wide").map(Core::short_name), Some("GenPlus Wide"));
    assert_eq!(Core::by_key("mednafen_pce_fast").map(Core::short_name), Some("Beetle PCE"));
    assert_eq!(Core::by_key("mednafen_wswan").map(Core::short_name), Some("Beetle WSwan"));
    assert_eq!(Core::by_key("doublecherrygb").map(Core::short_name), Some("DoubleCherry"));
    assert_eq!(Core::by_key("unknown"), None);
}

/// Each core's endings, as its info file names them.
const CORE_ENDINGS: [(&str, &[&str]); 28] = [
    ("bluemsx", &["rom", "ri", "mx1", "mx2", "dsk", "col", "sg", "sc", "sf", "cas"]),
    ("doublecherrygb", &["cgb", "dmg", "gb", "gbc", "sgb"]),
    ("fceumm", &["fds", "nes", "unif", "unf"]),
    ("gambatte", &["gb", "gbc", "dmg"]),
    ("gearboy", &["gb", "dmg", "gbc", "cgb", "sgb"]),
    ("gearsystem", &["sms", "gg", "sg", "mv", "bin", "rom"]),
    ("genesis_plus_gx", &["mdx", "md", "smd", "gen", "bin", "sms", "bms", "gg", "sg", "68k", "sgd"]),
    ("genesis_plus_gx_wide", &["mdx", "md", "smd", "gen", "bin", "sms", "bms", "gg", "sg", "68k", "sgd"]),
    ("mednafen_ngp", &["ngp", "ngc", "ngpc", "npc"]),
    ("mednafen_pce_fast", &["pce"]),
    ("mednafen_vb", &["vb", "vboy", "bin"]),
    ("mednafen_wswan", &["ws", "wsc", "pc2", "pcv2"]),
    ("mgba", &["gb", "gbc", "gba"]),
    ("nestopia", &["nes", "fds", "unf", "unif", "nsf"]),
    ("picodrive", &["bin", "gen", "smd", "md", "32x", "sms", "gg", "sg", "sc", "68k", "sgd", "pco"]),
    ("pokemini", &["min"]),
    ("prosystem", &["a78", "bin", "cdf"]),
    ("quicknes", &["nes"]),
    ("race", &["ngp", "ngc", "ngpc", "npc"]),
    ("smsplus", &["sms", "bin", "rom", "col", "gg", "sg"]),
    ("snes9x", &["smc", "sfc", "swc", "fig", "bs", "st"]),
    ("snes9x2002", &["smc", "fig", "sfc", "gd3", "gd7", "dx2", "bsx", "swc"]),
    ("snes9x2005", &["smc", "fig", "sfc", "gd3", "gd7", "dx2", "bsx", "swc"]),
    ("snes9x2005_plus", &["smc", "fig", "sfc", "gd3", "gd7", "dx2", "bsx", "swc"]),
    ("snes9x2010", &["smc", "fig", "sfc", "gd3", "gd7", "dx2", "bsx", "swc"]),
    ("stella", &["a26", "bin"]),
    ("stella2014", &["a26", "bin"]),
    ("tgbdual", &["cgb", "dmg", "gb", "gbc", "sgb"]),
];

#[test]
fn every_core_takes_the_endings_its_info_file_names() {
    let mut cores: Vec<(&str, &[&str])> =
        System::ALL.into_iter().flat_map(System::cores).map(|core| (core.key, core.endings)).collect();
    cores.sort_unstable();
    cores.dedup();
    assert_eq!(cores, CORE_ENDINGS);
}

/// Each system's endings, as its cores' info files name them.
const SYSTEM_ENDINGS: [(System, &[&str]); 15] = [
    (System::Nes, &["nes", "fds", "unf", "unif"]),
    (System::Snes, &["sfc", "smc", "swc", "fig", "bs", "bsx", "st", "gd3", "gd7", "dx2"]),
    (System::Md, &["md", "gen", "smd", "bin"]),
    (System::Sms, &["sms", "bin", "rom"]),
    (System::Gg, &["gg", "bin", "rom"]),
    (System::Sg, &["sg", "bin", "rom"]),
    (System::Gb, &["gb", "sgb", "dmg"]),
    (System::Gbc, &["gbc", "cgb"]),
    (System::Pce, &["pce"]),
    (System::Vb, &["vb", "vboy", "bin"]),
    (System::Ngp, &["ngp", "ngc", "ngpc", "npc"]),
    (System::Ws, &["ws", "wsc", "pc2", "pcv2"]),
    (System::A26, &["a26", "bin"]),
    (System::A78, &["a78", "bin"]),
    (System::Min, &["min"]),
];

#[test]
fn each_system_has_the_endings_its_cores_name() {
    assert_eq!(SYSTEM_ENDINGS.map(|(system, _)| system), System::ALL);
    for (system, endings) in SYSTEM_ENDINGS {
        assert_eq!(system.endings(), endings, "{}", system.key());
    }
}

/// The core of `key`.
fn core(key: &str) -> Core {
    System::ALL.into_iter().flat_map(System::cores).find(|core| core.key == key).copied().unwrap()
}

#[test]
fn no_core_is_said_to_take_a_disc_a_set_of_discs_or_an_archive() {
    let left = ["cue", "iso", "chd", "ccd", "toc", "m3u", "zip", "7z"];
    for core in System::ALL.into_iter().flat_map(System::cores) {
        assert!(core.endings.iter().all(|ending| !left.contains(ending)), "{}: {:?}", core.key, core.endings);
    }
}

#[test]
fn the_first_installed_core_that_names_the_ending_starts_the_game() {
    let games =
        ["/roms/sg/Hero.rom", "/roms/nes/Disk.fds", "/roms/snes/Turbo.st", "/roms/gb/Super.sgb", "/roms/sg/Hero.bin"];
    let fs = card("by-ending", &games);
    let started = |path: &str, keys: &[&str]| {
        let titles: Vec<Title> = keys.iter().map(|key| title(core(key).title_id(), "")).collect();
        prepare(&fs, Some(&titles), path).map(|launching| launching.core.key)
    };
    assert_eq!(started("/roms/sg/Hero.rom", &["genesis_plus_gx", "gearsystem"]), Ok("gearsystem"));
    // Installed but naming no such ending: the first that does.
    let refused = [
        ("/roms/nes/Disk.fds", "quicknes", "fceumm"),
        ("/roms/snes/Turbo.st", "snes9x2010", "snes9x"),
        ("/roms/gb/Super.sgb", "gambatte", "gearboy"),
        ("/roms/sg/Hero.bin", "bluemsx", "genesis_plus_gx"),
    ];
    for (path, only, named) in refused {
        assert_eq!(started(path, &[only]), Err(Failure::CoreMissing), "{path}");
        assert_eq!(System::of(path).and_then(|system| system.taking(path)).map(|core| core.key), Some(named));
        assert_eq!(started(path, &[only, named]), Ok(named), "{path}");
    }
}

#[test]
fn the_first_core_installed_starts_the_game_from_its_media() {
    let fs = card("installed", &[STAR_QUEST]);
    let titles = [title(QUICKNES, ""), title(NESTOPIA, "RARCH-NESTOPIA"), title(0x0004_0000_0005_5D00, "")];
    let launching = prepare(&fs, Some(&titles), STAR_QUEST).unwrap();
    assert_eq!(launching.core.name, "Nestopia Libretro");
    let Power::LaunchWith(id, media, handoff) = launching.power else { panic!("not a launch with a parameter") };
    assert_eq!((id, media, &*handoff), (NESTOPIA, Media::Sd, &super::handoff(STAR_QUEST).unwrap()));
    // An unread product code counts; another app's code does not.
    let nand = Title { media: Some(Media::Nand), ..title(FCEUMM, "") };
    assert!(matches!(
        prepare(&fs, Some(&[nand]), STAR_QUEST).unwrap().power,
        Power::LaunchWith(FCEUMM, Media::Nand, _)
    ));
    let other = [title(FCEUMM, "CTR-P-ABCE")];
    assert_eq!(prepare(&fs, Some(&other), STAR_QUEST), Err(Failure::CoreMissing));
    let card_title = [Title { media: Some(Media::GameCard), ..title(FCEUMM, "RARCH-FCEUMM") }];
    assert_eq!(prepare(&fs, Some(&card_title), STAR_QUEST), Err(Failure::CoreMissing));
}

#[test]
fn a_core_is_found_by_the_product_its_title_keeps() {
    let fs = card("product", &["/roms/gen/Racer.gen"]);
    let wide = System::Md.cores().iter().find(|core| core.key == "genesis_plus_gx_wide").unwrap();
    let titles = [title(wide.title_id(), "RARCH-GENPLUSGXW")];
    assert_eq!(prepare(&fs, Some(&titles), "/roms/gen/Racer.gen").map(|launching| launching.core.key), Ok(wide.key));
}

#[test]
fn without_a_game_the_same_core_starts_by_the_plain_jump_whatever_the_path() {
    let titles = [title(QUICKNES, ""), title(NESTOPIA, "RARCH-NESTOPIA")];
    let fs = card("alone", &[STAR_QUEST]);
    let game = prepare(&fs, Some(&titles), STAR_QUEST).unwrap();
    let plain = Ok(Launching { core: game.core, power: Power::Launch(NESTOPIA, Media::Sd) });
    // Too long, unreadable for RetroArch, on no card: all start.
    let long = format!("/roms/nes/{}/Long.nes", "a".repeat(600));
    for path in [STAR_QUEST, "/roms/nes/Hack.zip#1.nes", long.as_str()] {
        assert_eq!(prepare_menu(Some(&titles), path), plain, "{path}");
    }
    let nand = Title { media: Some(Media::Nand), ..title(FCEUMM, "") };
    assert_eq!(prepare_menu(Some(&[nand]), STAR_QUEST).unwrap().power, Power::Launch(FCEUMM, Media::Nand));
    assert_eq!(prepare_menu(None, STAR_QUEST), Err(Failure::TitlesUnread));
    assert_eq!(prepare_menu(Some(&[]), STAR_QUEST), Err(Failure::CoreMissing));
    let gambatte = [title(0x0004_0000_0BAC_0100, "")];
    assert_eq!(prepare_menu(Some(&gambatte), "/roms/gb/Super.sgb"), Err(Failure::CoreMissing));
    assert_eq!(prepare_menu(Some(&titles), "/roms/nds/Kart.nds"), Err(Failure::NotLaunchable));
}

#[test]
fn a_launch_is_refused_until_titles_core_and_file_are_there() {
    let fs = card("refused", &["/roms/nes/Folder.nes/inside.txt"]);
    let titles = [title(FCEUMM, "RARCH-FCEUMM")];
    assert_eq!(prepare(&fs, None, STAR_QUEST), Err(Failure::TitlesUnread));
    assert_eq!(prepare(&fs, Some(&[]), STAR_QUEST), Err(Failure::CoreMissing));
    assert_eq!(prepare(&fs, Some(&titles), STAR_QUEST), Err(Failure::NotFound));
    assert_eq!(prepare(&fs, Some(&titles), "/roms/nes/Folder.nes"), Err(Failure::NotFound));
    assert_eq!(prepare(&fs, Some(&titles), "/roms/nds/Kart.nds"), Err(Failure::NotLaunchable));
    // A Game Boy core does not start a NES game.
    assert_eq!(prepare(&fs, Some(&[title(0x0004_0000_0BAC_0100, "")]), STAR_QUEST), Err(Failure::CoreMissing));
}
