use std::path::PathBuf;

use super::*;
use crate::config::Settings;
use crate::host::HostFs;
use crate::retroarch::system::{System, holds_game};
use crate::roms::places::tests::table;
use crate::state::Kind as JobKind;
use crate::storage::RELEASES_FILE;

mod cut;
mod texts;
mod uninstall;

/// The kept table, as a card file.
fn kept() -> (&'static str, Vec<u8>) {
    (&RELEASES_FILE[1..], table().into_bytes())
}

/// A DS header with a banner naming `name`.
fn nds(title: &str, code: &str, name: &str, unit: u8) -> Vec<u8> {
    let banner_at = 0x200;
    let mut bytes = vec![0u8; banner_at + banner::SIZE];
    bytes[..title.len()].copy_from_slice(title.as_bytes());
    bytes[0x0C..0x10].copy_from_slice(code.as_bytes());
    bytes[0x12] = unit;
    bytes[0x68..0x6C].copy_from_slice(&(banner_at as u32).to_le_bytes());
    bytes[banner_at] = 1;
    // The English title, then one red pixel.
    let english = banner_at + 0x240 + 0x100;
    for (i, unit) in name.encode_utf16().enumerate() {
        bytes[english + 2 * i..english + 2 * i + 2].copy_from_slice(&unit.to_le_bytes());
    }
    bytes[banner_at + 0x222..banner_at + 0x224].copy_from_slice(&0x001Fu16.to_le_bytes());
    bytes[banner_at + 0x20] = 0x01;
    bytes
}

/// A GBA header with `title` and `code`.
fn gba(title: &str, code: &str) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x200];
    bytes[0xA0..0xA0 + title.len()].copy_from_slice(title.as_bytes());
    bytes[0xAC..0xAC + code.len()].copy_from_slice(code.as_bytes());
    bytes
}

fn root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/roms-unit").join(name)
}

fn card(name: &str, files: &[(&str, Vec<u8>)]) -> HostFs {
    let root = root(name);
    std::fs::remove_dir_all(&root).ok();
    for (path, bytes) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    HostFs::new(&root).unwrap()
}

fn launchers_card(name: &str) -> HostFs {
    card(name, &launchers_card_files())
}

/// Both launchers' settings, games and saves.
fn launchers_card_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("_nds/TWiLightMenu/settings.ini", b"[SRLOADER]\nROM_FOLDER = sd:/roms/nds\n".to_vec()),
        ("3ds/open_agb_firm/lastdir.txt", b"sdmc:/gba\0".to_vec()),
        ("3ds/open_agb_firm/config.ini", b"[general]\nuseSavesFolder=false\n".to_vec()),
        ("roms/nds/Dash Karts DS.nds", nds("DASHKARTS DS", "AMCE", "Dash Karts DS\nNintendo", 0)),
        ("roms/nds/saves/Dash Karts DS.sav", vec![0; 512]),
        ("roms/nds/Tiny.nds", vec![0xFF; 3]),
        ("roms/nds/notes.txt", b"x".to_vec()),
        ("roms/dsi/Ware.nds", nds("WARE", "KAAE", "Ware\nMaker", 3)),
        ("gba/Emerald.gba", gba("GREEN GEM 01", "BPEE")),
        ("gba/Emerald.sav", vec![0; 128]),
        ("gba/Homebrew.gba", gba("", "")),
        kept(),
    ]
}

fn scanned(fs: &HostFs, known: &[Arc<Rom>]) -> (Vec<Arc<Rom>>, (u64, u64, u32)) {
    let state = State::new(Settings::default());
    let job = state.begin(JobKind::TitleScan.into(), 0, Reach::Anywhere);
    let known = Scanned { roms: known.to_vec(), ..Scanned::default() };
    let mut found = scan(fs, &Places::read(fs), &known, 1, &job.transfer).roms;
    found.sort_by(|left, right| left.path.cmp(&right.path));
    let transfer = &job.transfer;
    (found, (transfer.done(), transfer.total(), transfer.found()))
}

#[test]
fn the_launchers_folders_list_their_games() {
    let fs = launchers_card("both");
    let (found, counts) = scanned(&fs, &[]);
    let paths: Vec<&str> = found.iter().map(|rom| rom.path.as_str()).collect();
    let expected = [
        "/gba/Emerald.gba",
        "/gba/Homebrew.gba",
        "/roms/dsi/Ware.nds",
        "/roms/nds/Dash Karts DS.nds",
        "/roms/nds/Tiny.nds",
    ];
    assert_eq!(paths, expected);
    assert_eq!(counts, (5, 5, 5));
    let [emerald, homebrew, ware, kart, tiny] = [0, 1, 2, 3, 4].map(|i| &found[i]);
    assert_eq!((kart.name(), kart.publisher(), kart.code.as_str()), ("Dash Karts DS", "Nintendo", "AMCE"));
    assert_eq!((kart.title.as_str(), kart.kind, kart.is_dsi_only), ("DASHKARTS DS", RomKind::Ds, false));
    assert!(kart.small.as_ref().is_some_and(|pixels| pixels.len() == 24 * 24));
    assert_eq!(kart.save, Some(SaveFile { path: "/roms/nds/saves/Dash Karts DS.sav".into(), size: 512 }));
    assert!(ware.is_dsi_only && ware.save.is_none());
    assert_eq!((emerald.name(), emerald.code.as_str(), emerald.kind), ("Emerald", "BPEE", RomKind::Gba));
    assert_eq!(emerald.title, "GREEN GEM 01");
    assert_eq!(emerald.save.as_ref().map(|save| save.path.as_str()), Some("/gba/Emerald.sav"));
    assert_eq!((homebrew.name(), homebrew.publisher()), ("Homebrew", ""));
    assert_eq!((tiny.name(), tiny.code.as_str(), tiny.small.is_none()), ("Tiny.nds", "", true));
    assert!(large_icon(&fs, &kart.path).is_some_and(|pixels| pixels.len() == 48 * 48));
    assert!(large_icon(&fs, &tiny.path).is_none() && large_icon(&fs, "/none.nds").is_none());
}

#[test]
fn unchanged_games_keep_their_reading_and_follow_their_saves() {
    let fs = launchers_card("known");
    let (found, _) = scanned(&fs, &[]);
    let mut known = found.clone();
    known[3] = Arc::new(Rom { title: "kept".into(), save: None, ..Rom::clone(&known[3]) });
    known[0] = Arc::new(Rom { size: 1, title: "stale".into(), ..Rom::clone(&known[0]) });
    let (again, _) = scanned(&fs, &known);
    assert_eq!((again[3].title.as_str(), again[3].save.is_some()), ("kept", true));
    assert_eq!(again[0].title, "GREEN GEM 01");
    assert!(Arc::ptr_eq(&again[1], &found[1]));
}

#[test]
fn saves_follow_open_agb_firms_setting() {
    let files = [
        ("gba/Emerald.gba", gba("GREEN GEM 01", "BPEE")),
        ("gba/Emerald.sav", vec![0; 128]),
        ("gba/RPG/Amber Coast.gba", gba("Golden_Sun_A", "AGSE")),
        ("3ds/open_agb_firm/saves/Emerald.sav", vec![0; 64]),
        ("3ds/open_agb_firm/saves/Amber Coast.sav", vec![0; 32]),
        kept(),
    ];
    let fs = card("agb-saves", &files);
    let (found, _) = scanned(&fs, &[]);
    assert_eq!(found[0].save, Some(SaveFile { path: "/3ds/open_agb_firm/saves/Emerald.sav".into(), size: 64 }));
    assert_eq!(found[1].save.as_ref().map(|save| save.size), Some(32));
}

#[test]
fn subfolders_are_read_within_bounds() {
    let deep = "roms/nds/a/b/c/d/Deep.nds";
    let files = [
        ("roms/nds/RPG/Clock Trigger.nds", nds("CLOCK", "YQUE", "Clock Trigger\nExample Studio", 0)),
        ("roms/nds/RPG/saves/Clock Trigger.sav", vec![0; 64]),
        ("roms/nds/RPG/saves/Stray.nds", vec![0; 4]),
        ("roms/nds/a/b/c/Third.nds", vec![0; 4]),
        (deep, vec![0; 4]),
        ("roms/nds/.hidden/Hidden.nds", vec![0; 4]),
        ("roms/nds/dsi/Twice.nds", vec![0; 4]),
        ("_nds/TWiLightMenu/settings.ini", b"ROM_FOLDER = sd:/roms/nds\n".to_vec()),
        kept(),
    ];
    let fs = card("subfolders", &files);
    let (found, _) = scanned(&fs, &[]);
    let paths: Vec<&str> = found.iter().map(|rom| rom.path.as_str()).collect();
    let expected = ["/roms/nds/RPG/Clock Trigger.nds", "/roms/nds/a/b/c/Third.nds", "/roms/nds/dsi/Twice.nds"];
    assert_eq!(paths, expected);
    assert_eq!(found[0].save.as_ref().map(|save| save.path.as_str()), Some("/roms/nds/RPG/saves/Clock Trigger.sav"));
}

#[test]
fn a_folder_inside_another_is_read_once() {
    let files = [
        ("roms/dsi/Ware.nds", nds("WARE", "KAAE", "Ware\nMaker", 3)),
        ("_nds/TWiLightMenu/settings.ini", b"ROM_FOLDER = sd:/roms\n".to_vec()),
        kept(),
    ];
    let (found, counts) = scanned(&card("nested", &files), &[]);
    assert_eq!((found.len(), counts), (1, (1, 1, 1)));
}

#[test]
fn hidden_and_mac_side_files_are_not_games() {
    let mut files = launchers_card_files();
    files.extend([
        ("roms/nds/._Dash Karts DS.nds", vec![0; 4096]),
        ("gba/._Emerald.gba", vec![0; 4096]),
        ("gba/.Spare.gba", gba("SPARE", "ASPE")),
    ]);
    let (found, counts) = scanned(&card("side-files", &files), &[]);
    assert_eq!((found.len(), counts), (5, (5, 5, 5)));
    assert!(found.iter().all(|rom| !rom.file_name().starts_with('.')));
}

#[test]
fn many_folders_are_read_only_up_to_the_bound() {
    let files: Vec<(String, Vec<u8>)> =
        (0..FOLDERS_MAX + 8).map(|i| (format!("gba/{i:03}/Game {i}.gba"), gba("", ""))).collect();
    let mut files: Vec<(&str, Vec<u8>)> = files.iter().map(|(path, bytes)| (path.as_str(), bytes.clone())).collect();
    files.push(kept());
    let (found, _) = scanned(&card("many", &files), &[]);
    // The GBA folder itself counts as one read.
    assert_eq!(found.len(), FOLDERS_MAX - 1);
}

#[test]
fn without_the_table_no_game_folder_is_read() {
    let fs = card("no-table", &[("roms/nds/Game.nds", vec![0; 4]), ("gba/Race.gba", gba("", ""))]);
    let (found, counts) = scanned(&fs, &[]);
    assert!(found.is_empty() && counts == (0, 0, 0));
}

/// A Mega Drive image's start: its stack and first instruction.
fn vectors() -> Vec<u8> {
    vec![0x00, 0xFF, 0xFE, 0x00, 0x00, 0x00, 0x02, 0x00]
}

#[test]
fn a_text_file_named_as_a_mega_drive_game_is_not_one() {
    let files = [
        ("roms/gen/README.md", b"# Racers\n\nCopy games here.\n".to_vec()),
        ("roms/gen/Racer.md", vectors()),
        ("roms/gen/Empty.md", Vec::new()),
        ("roms/gen/Plain.gen", b"SEGA".to_vec()),
    ];
    let fs = card("text-md", &files);
    let (found, _) = scanned(&fs, &[]);
    let names: Vec<&str> = found.iter().map(|rom| rom.file_name()).collect();
    assert_eq!(names, ["Plain.gen", "Racer.md"]);
    assert!(holds_game(&fs, "/roms/gen/Racer.md") && !holds_game(&fs, "/roms/gen/README.md"));
    // Unchanged in size and time, a listed game is kept.
    let racer = root("text-md").join("roms/gen/Racer.md");
    let written = std::fs::metadata(&racer).unwrap().modified().unwrap();
    std::fs::write(&racer, b"# Notes!").unwrap();
    std::fs::File::options().write(true).open(&racer).unwrap().set_modified(written).unwrap();
    assert_eq!(scanned(&fs, &found).0.len(), 2);
}

#[test]
fn a_mega_drive_md_file_with_a_byte_order_mark_is_text() {
    let utf16 = |mark: [u8; 2], unit: fn(u16) -> [u8; 2]| {
        let units = "# Readme\r\n".encode_utf16().flat_map(unit);
        mark.into_iter().chain(units).collect::<Vec<u8>>()
    };
    let files = [
        ("roms/gen/Little.md", utf16([0xFF, 0xFE], u16::to_le_bytes)),
        ("roms/gen/Big.md", utf16([0xFE, 0xFF], u16::to_be_bytes)),
        ("roms/gen/Eight.md", b"\xEF\xBB\xBF# Notes\0".to_vec()),
        ("roms/gen/Racer.md", vectors()),
    ];
    let fs = card("marked-md", &files);
    for name in ["Little", "Big", "Eight"] {
        assert!(!holds_game(&fs, &format!("/roms/gen/{name}.md")), "{name}");
    }
    assert!(holds_game(&fs, "/roms/gen/Racer.md"));
}

#[test]
fn the_text_rule_reads_a_files_first_256_bytes() {
    let zero_at = |at: usize| {
        let mut bytes = vec![b'a'; 300];
        bytes[at] = 0;
        bytes
    };
    let fs = card("head-md", &[("roms/gen/Last.md", zero_at(255)), ("roms/gen/Past.md", zero_at(256))]);
    assert!(holds_game(&fs, "/roms/gen/Last.md") && !holds_game(&fs, "/roms/gen/Past.md"));
}

#[test]
fn older_systems_games_are_listed_from_their_folders_after_the_launchers() {
    let game = |path: &'static str| (path, b"NES\x1a".to_vec());
    let mut files = vec![
        game("roms/nes/Star Quest.nes"),
        game("roms/nes/Star Quest.sav"),
        game("roms/nes/More/Moon Ranger.NES"),
        game("roms/nes/Pack.zip"),
        game("roms/nes/Racer.sfc"),
        game("roms/gb/Pocket.gb"),
        game("roms/gb/Pocket Color.gbc"),
        game("roms/gb/Pocket Classic.dmg"),
        game("roms/nes/Setup.dmg"),
        ("roms/gen/Road Blaster.md", vectors()),
        game("docs/Notes.md"),
    ];
    let (found, _) = scanned(&card("retro-alone", &files), &[]);
    let kinds: Vec<(&str, RomKind)> = found.iter().map(|rom| (rom.name(), rom.kind)).collect();
    let expected = [
        ("Pocket Classic", RomKind::Retro(System::Gb)),
        ("Pocket Color", RomKind::Retro(System::Gbc)),
        ("Pocket", RomKind::Retro(System::Gb)),
        ("Road Blaster", RomKind::Retro(System::Md)),
        ("Moon Ranger", RomKind::Retro(System::Nes)),
        ("Racer", RomKind::Retro(System::Snes)),
        ("Star Quest", RomKind::Retro(System::Nes)),
    ];
    assert_eq!(kinds, expected);
    assert!(found.iter().all(|rom| rom.save.is_none() && rom.title.is_empty()));
    // The limit cuts older systems' games before the launchers'.
    files.extend([kept(), ("roms/nds/Dash Karts DS.nds", nds("DASHKARTS DS", "AMCE", "Dash Karts DS", 0))]);
    let fs = card("retro-after", &files);
    let state = State::new(Settings::default());
    let job = state.begin(JobKind::TitleScan.into(), 0, Reach::Anywhere);
    let found = scan(&fs, &Places::read(&fs), &Scanned::default(), 1, &job.transfer).roms;
    assert_eq!((found.len(), found[0].kind), (8, RomKind::Ds));
}

/// A DS header whose ARM9 code starts `words`.
fn coded(code: &str, words: [u32; 4]) -> Vec<u8> {
    let mut bytes = nds("STARFIELD", code, "Starfield\nMaker", 0);
    let at = bytes.len() as u32;
    bytes[0x20..0x24].copy_from_slice(&at.to_le_bytes());
    bytes[0x24..0x28].copy_from_slice(&0x0200_0000u32.to_le_bytes());
    bytes[0x28..0x2C].copy_from_slice(&0x0200_0000u32.to_le_bytes());
    bytes.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    bytes
}

#[test]
fn a_ds_file_is_homebrew_unless_its_code_starts_as_nintendos_sdk_builds_it() {
    let sdk: [u32; 4] = [0xE3A0_C301, 0xE58C_C208, 0xEB00_0010, 0xE3A0_0000];
    let older_sdk = [0xE3A0_C301, 0xE58C_C208, 0xE1DC_00B6, 0xE350_0000];
    let splash = [0xEA00_0004, 0xE58C_C208, 0xEAFF_FFFF, 0xE1DC_00B6];
    let libnds = [0xE3A0_0301, 0xE580_0208, 0xE3A0_0013, 0xE129_F000];
    let mut early = coded("BIGE", libnds);
    let at = early.len() - 16 + 0x800;
    early.resize(at, 0);
    early.extend(sdk.iter().flat_map(|word| word.to_le_bytes()));
    let files = [
        ("sdk.nds", coded("AMCE", sdk)),
        ("older.nds", coded("AMCE", older_sdk)),
        ("splash.nds", coded("AMCE", splash)),
        ("early.nds", early),
        ("libnds.nds", coded("####", libnds)),
        ("modcrypted.nds", coded("HNAE", libnds)),
        ("near.nds", coded("AMCE", [0xE3A0_C301, 0xE58C_C208, 0xE1A0_0000, 0xE1A0_0000])),
        ("unset.nds", nds("BARE", "ABCE", "Bare\nMaker", 0)),
    ];
    let fs = card("homebrew", &files.iter().map(|(name, bytes)| (*name, bytes.clone())).collect::<Vec<_>>());
    let is_homebrew =
        |name: &str| header::read(fs.open(&format!("/{name}")).unwrap().as_mut(), RomKind::Ds).unwrap().is_homebrew;
    let found: Vec<bool> = files.iter().map(|(name, _)| is_homebrew(name)).collect();
    assert_eq!(found, [false, false, false, false, true, false, true, false]);
}

#[test]
fn a_macs_side_file_beside_an_older_systems_game_is_not_listed() {
    let files = [("roms/nes/Star Quest.nes", b"NES\x1a".to_vec()), ("roms/nes/._Star Quest.nes", vec![0; 4096])];
    let (found, _) = scanned(&card("retro-side-file", &files), &[]);
    let names: Vec<&str> = found.iter().map(|rom| rom.file_name()).collect();
    assert_eq!(names, ["Star Quest.nes"]);
}
