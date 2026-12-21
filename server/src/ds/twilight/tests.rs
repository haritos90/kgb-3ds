use std::path::PathBuf;

use super::*;
use crate::homebrew::games::{GameFolder, Games, Reading};
use crate::host::HostFs;
use crate::message::Message;
use crate::storage::{CHECKED_FILE, REMOVED_FILE};

const TWILIGHT: u64 = 0x0004_8004_5352_4C41;
const SETTINGS: &str = "/_nds/TWiLightMenu/settings.ini";
const GAME: &str = "/roms/nds/Dash Kart.nds";
/// TWiLight Menu++'s own file, as its menu leaves it.
const WRITTEN: &str =
    "[SRLOADER]\r\nROM_FOLDER = sd:/roms/nds\r\nROM_PATH = sd:/roms/nds/Old.nds\r\nAUTORUNGAME = 0\r\n";

/// The table's TWiLight Menu++ row.
fn release() -> Release {
    let reading = Reading { file: SETTINGS.into(), key: "ROM_FOLDER".into() };
    let folder = GameFolder { holds: Holds::DsGames, default: "/roms/nds".into(), reading: Some(reading) };
    let games = Games { folders: vec![folder], ..Games::default() };
    Release { name: "TWiLight Menu++".into(), ids: vec![TWILIGHT], games, ..Release::default() }
}

fn launcher() -> Launcher {
    Launcher::find(&[release()]).unwrap()
}

/// TWiLight Menu++ installed on NAND.
fn titles() -> Vec<Title> {
    vec![Title { id: TWILIGHT, media: Some(Media::Nand), ..Title::default() }]
}

/// A game header: a retail game's hooks are set.
fn header(is_homebrew: bool) -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    if !is_homebrew {
        bytes[0x70..0x74].copy_from_slice(&0x0200_0A58u32.to_le_bytes());
        bytes[0x74..0x78].copy_from_slice(&0x0238_0158u32.to_le_bytes());
    }
    bytes
}

/// A card holding `files`, its root to look at.
fn card(name: &str, files: &[(&str, &[u8])]) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/twilight-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    for (path, bytes) in files {
        let path = root.join(path.trim_start_matches('/'));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    // The app makes its folder as it starts.
    std::fs::create_dir_all(root.join(&card::dirs::APP[1..])).unwrap();
    (root.clone(), HostFs::new(&root).unwrap())
}

/// A whole program, by its size.
fn bootstrap() -> Vec<u8> {
    vec![1; 16 * 1024]
}

/// A card ready for a retail launch with `settings`.
fn ready(name: &str, settings: &str) -> (PathBuf, HostFs) {
    let (program, game) = (bootstrap(), header(false));
    let menu = (MENU_PROGRAM, program.as_slice());
    card(name, &[(SETTINGS, settings.as_bytes()), (BOOTSTRAPS[0][0], &program), menu, (GAME, game.as_slice())])
}

fn read(root: &std::path::Path, path: &str) -> Option<String> {
    std::fs::read_to_string(root.join(path.trim_start_matches('/'))).ok()
}

fn launch(fs: &HostFs) -> Result<Handover, Failure> {
    prepare(fs, Some(&launcher()), Some(&titles()), GAME)
}

#[test]
fn the_table_names_the_title_and_its_settings_file() {
    assert_eq!(launcher(), Launcher { title: TWILIGHT, settings: SETTINGS.into() });
    // Not a title ID, then not a DS launcher.
    let unique = Release { ids: vec![0xB_CFFF], ..release() };
    let gba = Games {
        folders: vec![GameFolder { holds: Holds::GbaGames, ..release().games.folders[0].clone() }],
        ..Games::default()
    };
    assert_eq!(Launcher::find(&[unique, Release { games: gba, ..release() }]), None);
}

#[test]
fn the_normal_way_sets_autorun_and_remembers_what_it_replaced() {
    let (root, fs) = ready("autorun", WRITTEN);
    let handover = launch(&fs).unwrap();
    assert_eq!(handover.power, Power::Launch(TWILIGHT, Media::Nand));
    handover.write(&fs).unwrap();
    let expected = "[SRLOADER]\r\nROM_FOLDER = sd:/roms/nds\r\nROM_PATH = sd:/roms/nds/Dash Kart.nds\r\nAUTORUNGAME = 1\r\n\
        LAUNCH_TYPE = 1\r\nPREVIOUS_USED_DEVICE = 0\r\nSLOT1_LAUNCHED = 0\r\nHOMEBREW_BOOTSTRAP = 0\r\n";
    assert_eq!(read(&root, SETTINGS).unwrap(), expected);
    assert_eq!(read(&root, AUTORUN_FILE).unwrap(), format!("{SETTINGS}\n0\n"));
    // The next start puts it back and forgets it.
    assert_eq!(put_back(&fs), Some(Note::autorun_restored("0")));
    assert_eq!(read(&root, SETTINGS).unwrap(), expected.replace("AUTORUNGAME = 1", "AUTORUNGAME = 0"));
    assert_eq!(read(&root, AUTORUN_FILE), None);
    assert_eq!(put_back(&fs), None);
}

#[test]
fn autorun_already_on_is_neither_remembered_nor_put_back() {
    let (root, fs) = ready("already-on", &WRITTEN.replace("AUTORUNGAME = 0", "AUTORUNGAME = 1"));
    launch(&fs).unwrap().write(&fs).unwrap();
    assert_eq!(read(&root, AUTORUN_FILE), None);
    assert_eq!(put_back(&fs), None);
    assert!(read(&root, SETTINGS).unwrap().contains("AUTORUNGAME = 1"));
}

#[test]
fn a_missing_autorun_key_is_put_back_as_off() {
    let (root, fs) = ready("no-key", "[SRLOADER]\nROM_FOLDER = sd:/roms/nds\n");
    launch(&fs).unwrap().write(&fs).unwrap();
    assert!(read(&root, SETTINGS).unwrap().ends_with("HOMEBREW_BOOTSTRAP = 0\nAUTORUNGAME = 1\n"));
    assert_eq!(put_back(&fs), Some(Note::autorun_restored("0")));
    assert!(read(&root, SETTINGS).unwrap().ends_with("HOMEBREW_BOOTSTRAP = 0\nAUTORUNGAME = 0\n"));
}

#[test]
fn a_gone_settings_file_drops_the_remembered_value() {
    let (root, fs) = ready("gone", WRITTEN);
    launch(&fs).unwrap().write(&fs).unwrap();
    std::fs::remove_file(root.join(&SETTINGS[1..])).unwrap();
    assert_eq!(put_back(&fs).map(|note| note.message), Some(Message::AutorunNotRestored));
    assert_eq!((read(&root, AUTORUN_FILE), read(&root, SETTINGS)), (None, None));
}

#[test]
fn a_marker_of_a_launch_that_never_happened_changes_nothing() {
    let marker = format!("{SETTINGS}\n0\n");
    let (root, fs) = card("never", &[(SETTINGS, WRITTEN.as_bytes()), (AUTORUN_FILE, marker.as_bytes())]);
    assert_eq!(put_back(&fs), None);
    assert_eq!((read(&root, SETTINGS).as_deref(), read(&root, AUTORUN_FILE)), (Some(WRITTEN), None));
    // An unreadable marker goes too, with a warning.
    let (root, fs) = card("garbled", &[(SETTINGS, WRITTEN.as_bytes()), (AUTORUN_FILE, b"what")]);
    assert_eq!(put_back(&fs).map(|note| note.message), Some(Message::AutorunNotRestored));
    assert_eq!((read(&root, SETTINGS).as_deref(), read(&root, AUTORUN_FILE)), (Some(WRITTEN), None));
}

#[test]
fn homebrew_uses_its_own_bootstrap_and_names_its_game_there() {
    let (program, game) = (bootstrap(), header(true));
    let ini = "[NDS-BOOTSTRAP]\r\nNDS_PATH = sd:/old.nds\r\nDEBUG = 0\r\nRAM_DRIVE_PATH = sd:/roms/snes/Old.smc\r\n";
    let files = [(SETTINGS, WRITTEN.as_bytes()), (BOOTSTRAPS[1][0], &program), (MENU_PROGRAM, &program), (GAME, &game)];
    let (root, fs) = card("homebrew", &[files.as_slice(), &[(BOOTSTRAP_SETTINGS, ini.as_bytes())]].concat());
    launch(&fs).unwrap().write(&fs).unwrap();
    assert!(read(&root, SETTINGS).unwrap().contains("HOMEBREW_BOOTSTRAP = 1\r\n"));
    let expected = "[NDS-BOOTSTRAP]\r\nNDS_PATH = sd:/roms/nds/Dash Kart.nds\r\nDEBUG = 0\r\n\
        RAM_DRIVE_PATH = sd:/null.img\r\nHOMEBREW_ARG = \r\n";
    assert_eq!(read(&root, BOOTSTRAP_SETTINGS).unwrap(), expected);
    // Without that file, the launch writes it.
    let (root, fs) = card("homebrew-no-ini", &files);
    launch(&fs).unwrap().write(&fs).unwrap();
    let new = "[NDS-BOOTSTRAP]\r\nNDS_PATH = sd:/roms/nds/Dash Kart.nds\r\nHOMEBREW_ARG = \r\nRAM_DRIVE_PATH = sd:/null.img\r\n";
    assert_eq!(read(&root, BOOTSTRAP_SETTINGS).unwrap(), new);
}

#[test]
fn the_header_hooks_tell_homebrew_and_a_short_header_reads_retail() {
    assert!(is_homebrew(&header(true)) && !is_homebrew(&header(false)));
    let mut one = header(true);
    one[0x74] = 1;
    assert!(!is_homebrew(&one) && !is_homebrew(&[0; 0x40]));
}

#[test]
fn each_guard_refuses_before_anything_is_written() {
    let (root, fs) = ready("guards", WRITTEN);
    let refused = |launcher: Option<&Launcher>, titles: Option<&[Title]>, path: &str| {
        prepare(&fs, launcher, titles, path).unwrap_err()
    };
    assert_eq!(refused(None, Some(&titles()), GAME), Failure::TwilightMissing);
    assert_eq!(refused(Some(&launcher()), Some(&[]), GAME), Failure::TwilightMissing);
    assert_eq!(refused(Some(&launcher()), None, GAME), Failure::TitlesUnread);
    assert_eq!(refused(Some(&launcher()), Some(&titles()), "/roms/nds/Gone.nds"), Failure::NotFound);
    assert_eq!(refused(Some(&launcher()), Some(&titles()), "/roms/nds"), Failure::NotFound);
    for path in ["/roms/a\nb.nds", "/roms/\u{1F3AE}.nds", "/roms/a.nds "] {
        std::fs::write(root.join(&path[1..]), header(false)).unwrap();
        assert_eq!(refused(Some(&launcher()), Some(&titles()), path), Failure::GamePathUnwritable, "{path:?}");
    }
    let mut dsi = header(false);
    dsi[0x12] = 3;
    std::fs::write(root.join("roms/nds/Ware.nds"), dsi).unwrap();
    assert_eq!(refused(Some(&launcher()), Some(&titles()), "/roms/nds/Ware.nds"), Failure::NotLaunchable);
    assert_eq!(read(&root, SETTINGS).as_deref(), Some(WRITTEN));
    // Letters of other scripts are written as they are.
    assert_eq!(sd_path("/roms/nds/Pokémon ポケモン.nds").as_deref(), Some("sd:/roms/nds/Pokémon ポケモン.nds"));
}

#[test]
fn a_game_in_the_undo_space_is_not_started() {
    let (root, fs) = ready("undo", WRITTEN);
    let kept = format!("{}/4/0.nds", card::dirs::UNDO);
    std::fs::create_dir_all(root.join(&card::dirs::UNDO[1..]).join("4")).unwrap();
    std::fs::write(root.join(&kept[1..]), header(false)).unwrap();
    let refused = prepare(&fs, Some(&launcher()), Some(&titles()), &kept);
    assert_eq!(refused.err(), Some(Failure::UndoPrivate));
    assert_eq!(read(&root, SETTINGS).as_deref(), Some(WRITTEN));
}

#[test]
fn a_first_start_finds_its_settings_written_and_skips_its_questions() {
    let (root, fs) = ready("unstarted", WRITTEN);
    std::fs::remove_file(root.join(&SETTINGS[1..])).unwrap();
    launch(&fs).unwrap().write(&fs).unwrap();
    let expected = "[SRLOADER]\r\nROM_PATH = sd:/roms/nds/Dash Kart.nds\r\nLAUNCH_TYPE = 1\r\nPREVIOUS_USED_DEVICE = 0\r\n\
        SLOT1_LAUNCHED = 0\r\nHOMEBREW_BOOTSTRAP = 0\r\nAUTORUNGAME = 1\r\nLANGUAGE_SET = 1\r\nREGION_SET = 1\r\n";
    assert_eq!(read(&root, SETTINGS).unwrap(), expected);
    // Put back as off, a missing key's value.
    assert_eq!(read(&root, AUTORUN_FILE).unwrap(), format!("{SETTINGS}\n0\n"));
    // Other sections stay; the missing one comes whole.
    let (root, fs) = ready("no-section", "[CUSTOM]\r\nTHEME = 1\r\n");
    launch(&fs).unwrap().write(&fs).unwrap();
    assert_eq!(read(&root, SETTINGS).unwrap(), format!("[CUSTOM]\r\nTHEME = 1\r\n\r\n{expected}"));
    // A section TWiLight Menu++ wrote keeps its own choices.
    let (root, fs) = ready("started", WRITTEN);
    launch(&fs).unwrap().write(&fs).unwrap();
    assert!(!read(&root, SETTINGS).unwrap().contains("LANGUAGE_SET"));
}

#[test]
fn twilight_menus_program_and_a_whole_nds_bootstrap_must_be_there() {
    let (whole, game) = (bootstrap(), header(false));
    let files = [(SETTINGS, WRITTEN.as_bytes()), (BOOTSTRAPS[0][0], &whole), (GAME, &game)];
    assert_eq!(launch(&card("no-menu", &files).1), Err(Failure::TwilightFilesMissing));
    let (_, fs) = card("no-bootstrap", &[(SETTINGS, WRITTEN.as_bytes()), (MENU_PROGRAM, &whole), (GAME, &game)]);
    assert_eq!(launch(&fs), Err(Failure::BootstrapMissing));
    let short =
        [(SETTINGS, WRITTEN.as_bytes()), (BOOTSTRAPS[0][0], &whole[1..]), (MENU_PROGRAM, &whole), (GAME, &game)];
    assert_eq!(launch(&card("short", &short).1), Err(Failure::BootstrapMissing));
    // The nightly choice asks for the nightly build.
    let (_, fs) = ready("nightly", &WRITTEN.replace("AUTORUNGAME = 0", "BOOTSTRAP_FILE = 1"));
    assert_eq!(launch(&fs), Err(Failure::BootstrapMissing));
}

/// Codes TWiLight Menu++ built, as bytes.
const CODES: &[u8] = &[0x10, 0x20, 0x30, 0x40, 0, 0, 0, 0xCF];
const OTHER_CODES: &[u8] = &[0x50, 0x60, 0x70, 0x80, 0, 0, 0, 0xCF];
/// Dash Kart's header code and header CRC16.
const KART: &[u8; 4] = b"ADKE";
const KART_CRC: u16 = 0x0A2B;
const PACK: &str = "/_nds/TWiLightMenu/extras/widescreen.pck";
const WIDE_BY_NAME: &str = "/_nds/TWiLightMenu/extras/widescreen/Dash Kart.nds.bin";
const WIDE_BY_CODE: &str = "/_nds/TWiLightMenu/extras/widescreen/ADKE-A2B.bin";

/// nds-bootstrap's settings as TWiLight Menu++ leaves them for `game`.
fn named(game: &str) -> String {
    format!("[NDS-BOOTSTRAP]\r\nNDS_PATH = sd:{game}\r\nSAV_PATH = sd:/roms/nds/saves/Old.sav\r\n")
}

/// A widescreen pack of code, header CRC16 and codes.
fn pack(entries: &[(&[u8; 4], u16, &[u8])]) -> Vec<u8> {
    let count = entries.len() as u32;
    let mut bytes = [b".PCK".as_slice(), &count.to_le_bytes(), &[0; 8]].concat();
    let mut offset = 16 + 16 * count;
    for (code, crc, codes) in entries {
        let size = codes.len() as u32;
        bytes.extend(
            [code.as_slice(), &crc.to_le_bytes(), &offset.to_le_bytes(), &size.to_le_bytes(), &[0; 2]].concat(),
        );
        offset += size;
    }
    entries.iter().for_each(|(_, _, codes)| bytes.extend_from_slice(codes));
    bytes
}

/// Files a card holds, by path.
type Files<'a> = [(&'a str, &'a [u8])];

/// A checked card ready for Dash Kart, with `files` beside.
fn with_codes(name: &str, files: &[(&str, &[u8])]) -> (PathBuf, HostFs) {
    let mut game = header(false);
    game[0x0C..0x10].copy_from_slice(KART);
    game[0x15E..0x160].copy_from_slice(&KART_CRC.to_le_bytes());
    let program = bootstrap();
    let ready = [(SETTINGS, WRITTEN.as_bytes()), (BOOTSTRAPS[0][0], &program), (MENU_PROGRAM, &program), (GAME, &game)];
    card(name, &[ready.as_slice(), &[(CHECKED_FILE, b"")], files].concat())
}

fn is_there(root: &std::path::Path, path: &str) -> bool {
    root.join(path.trim_start_matches('/')).exists()
}

#[test]
fn cheat_codes_built_for_another_game_go_and_the_next_start_says_so() {
    let ini = named("/roms/nds/Old.nds");
    let (root, fs) = with_codes("other-cheats", &[(BOOTSTRAP_SETTINGS, ini.as_bytes()), (codes::CHEATS, CODES)]);
    launch(&fs).unwrap().write(&fs).unwrap();
    assert!(!is_there(&root, codes::CHEATS));
    assert!(read(&root, SETTINGS).unwrap().contains("AUTORUNGAME = 1"), "the launch goes on");
    assert_eq!(removed(&fs), [Note::ds_codes_removed(codes::CHEATS)]);
    assert_eq!(removed(&fs), []);
}

#[test]
fn cheat_codes_built_for_this_game_stay() {
    let ini = named(GAME);
    let (root, fs) = with_codes("own-cheats", &[(BOOTSTRAP_SETTINGS, ini.as_bytes()), (codes::CHEATS, CODES)]);
    launch(&fs).unwrap().write(&fs).unwrap();
    assert_eq!(std::fs::read(root.join(&codes::CHEATS[1..])).unwrap(), CODES);
    assert_eq!(removed(&fs), []);
}

#[test]
fn the_first_check_removes_cheat_codes_even_when_named() {
    let ini = named(GAME);
    let (root, fs) = with_codes("first-check", &[(BOOTSTRAP_SETTINGS, ini.as_bytes()), (codes::CHEATS, CODES)]);
    std::fs::remove_file(root.join(&CHECKED_FILE[1..])).unwrap();
    launch(&fs).unwrap().write(&fs).unwrap();
    assert!(!is_there(&root, codes::CHEATS) && is_there(&root, CHECKED_FILE));
}

#[test]
fn without_a_sign_of_their_game_cheat_codes_go() {
    let cases: [(&str, Option<&[u8]>); 5] = [
        ("no-ini", None),
        ("no-path", Some(b"[NDS-BOOTSTRAP]\r\nSAV_PATH = sd:/roms/nds/saves/Dash Kart.sav\r\n".as_slice())),
        ("not-text", Some(b"[NDS-BOOTSTRAP]\r\nNDS_PATH = sd:/roms/nds/Dash Kart.nds\xFF\r\n".as_slice())),
        ("other-case", Some(b"[NDS-BOOTSTRAP]\r\nNDS_PATH = sd:/roms/nds/dash kart.nds\r\n".as_slice())),
        ("no-drive", Some(b"[NDS-BOOTSTRAP]\r\nNDS_PATH = /roms/nds/Dash Kart.nds\r\n".as_slice())),
    ];
    for (name, ini) in cases {
        let mut files = vec![(codes::CHEATS, CODES)];
        files.extend(ini.map(|ini| (BOOTSTRAP_SETTINGS, ini)));
        let (root, fs) = with_codes(name, &files);
        launch(&fs).unwrap().write(&fs).unwrap();
        assert!(!is_there(&root, codes::CHEATS), "{name}");
    }
}

#[test]
fn widescreen_codes_stay_only_when_the_menu_would_copy_the_same() {
    let own = pack(&[(b"ADAE", 0x1111, OTHER_CODES), (KART, KART_CRC, CODES)]);
    let any = pack(&[(KART, 0xFFFF, CODES)]);
    let revision = pack(&[(KART, 0x1234, CODES)]);
    let cases: [(&str, &Files, bool); 7] = [
        ("wide-pack", &[(PACK, own.as_slice())], true),
        ("wide-any", &[(PACK, any.as_slice())], true),
        ("wide-by-code", &[(WIDE_BY_CODE, CODES)], true),
        ("wide-by-name", &[(WIDE_BY_NAME, CODES), (PACK, any.as_slice())], true),
        ("wide-revision", &[(PACK, revision.as_slice())], false),
        ("wide-name-first", &[(WIDE_BY_NAME, OTHER_CODES), (WIDE_BY_CODE, CODES)], false),
        ("wide-none", &[], false),
    ];
    let ini = named(GAME);
    for (name, sources, is_kept) in cases {
        let files = [sources, &[(codes::WIDESCREEN, CODES), (BOOTSTRAP_SETTINGS, ini.as_bytes())]].concat();
        let (root, fs) = with_codes(name, &files);
        launch(&fs).unwrap().write(&fs).unwrap();
        assert_eq!(is_there(&root, codes::WIDESCREEN), is_kept, "{name}");
    }
    // Another game's codes go, this game's cheats stay.
    let files = [
        (PACK, own.as_slice()),
        (codes::WIDESCREEN, OTHER_CODES),
        (codes::CHEATS, CODES),
        (BOOTSTRAP_SETTINGS, ini.as_bytes()),
    ];
    let (root, fs) = with_codes("wide-other", &files);
    launch(&fs).unwrap().write(&fs).unwrap();
    assert_eq!((is_there(&root, codes::WIDESCREEN), is_there(&root, codes::CHEATS)), (false, true));
    assert_eq!(removed(&fs), [Note::ds_codes_removed(codes::WIDESCREEN)]);
}

#[test]
fn the_pack_is_searched_as_the_menu_searches_it() {
    // Stops after its code; reads one entry past the count.
    let after = pack(&[(KART, 0x1111, OTHER_CODES), (b"CCCE", 0, OTHER_CODES), (KART, KART_CRC, CODES)]);
    let mut past = pack(&[(b"AAAE", 0, OTHER_CODES), (KART, KART_CRC, CODES)]);
    past[4] = 1;
    for (name, bytes, is_kept) in [("pack-after", after, false), ("pack-past", past, true)] {
        let (root, fs) = with_codes(name, &[(PACK, &bytes), (codes::WIDESCREEN, CODES)]);
        launch(&fs).unwrap().write(&fs).unwrap();
        assert_eq!(is_there(&root, codes::WIDESCREEN), is_kept, "{name}");
    }
}

#[test]
fn with_no_codes_there_nothing_is_removed_or_said() {
    let (root, fs) = with_codes("no-codes", &[]);
    launch(&fs).unwrap().write(&fs).unwrap();
    assert_eq!((is_there(&root, REMOVED_FILE), removed(&fs)), (false, Vec::new()));
}

#[test]
fn a_refused_launch_removes_nothing() {
    let (root, fs) = with_codes("refused", &[(codes::CHEATS, CODES), (codes::WIDESCREEN, CODES)]);
    std::fs::remove_file(root.join(&BOOTSTRAPS[0][0][1..])).unwrap();
    assert_eq!(launch(&fs), Err(Failure::BootstrapMissing));
    assert!(is_there(&root, codes::CHEATS) && is_there(&root, codes::WIDESCREEN));
}

#[test]
fn a_removal_that_fails_leaves_twilight_menus_settings_as_they_were() {
    let (root, fs) = with_codes("stuck", &[]);
    std::fs::create_dir_all(root.join(&codes::CHEATS[1..])).unwrap();
    assert!(launch(&fs).unwrap().write(&fs).is_err());
    assert_eq!((read(&root, SETTINGS).as_deref(), read(&root, AUTORUN_FILE)), (Some(WRITTEN), None));
}

#[test]
fn the_cheat_database_and_game_settings_stay_byte_for_byte() {
    let kept: [(&str, &[u8]); 3] = [
        ("/_nds/TWiLightMenu/extras/usrcheat.dat", b"R4 CheatCode\0\0\0\x01\xFF"),
        ("/_nds/TWiLightMenu/gamesettings/Dash Kart.nds.ini", b"[GAMESETTINGS]\r\nWIDESCREEN = 1\r\n"),
        (PACK, b".PCK\x00\x00\x00\x00"),
    ];
    let (root, fs) =
        with_codes("kept", &[kept.as_slice(), &[(codes::CHEATS, CODES), (codes::WIDESCREEN, CODES)]].concat());
    launch(&fs).unwrap().write(&fs).unwrap();
    for (path, bytes) in kept {
        assert_eq!(std::fs::read(root.join(&path[1..])).unwrap(), bytes, "{path}");
    }
}

#[test]
fn homebrew_runs_without_any_codes() {
    let ini = named(GAME);
    let own = pack(&[(KART, KART_CRC, CODES)]);
    let (program, mut game) = (bootstrap(), header(true));
    game[0x0C..0x10].copy_from_slice(KART);
    game[0x15E..0x160].copy_from_slice(&KART_CRC.to_le_bytes());
    // As a retail game, both would stay.
    let files = [
        (SETTINGS, WRITTEN.as_bytes()),
        (BOOTSTRAPS[1][0], &program),
        (MENU_PROGRAM, &program),
        (GAME, &game),
        (BOOTSTRAP_SETTINGS, ini.as_bytes()),
        (CHECKED_FILE, b""),
        (PACK, &own),
        (codes::CHEATS, CODES),
        (codes::WIDESCREEN, CODES),
    ];
    let (root, fs) = card("homebrew-codes", &files);
    launch(&fs).unwrap().write(&fs).unwrap();
    assert!(!is_there(&root, codes::CHEATS) && !is_there(&root, codes::WIDESCREEN));
    let said = [Note::ds_codes_removed(codes::CHEATS), Note::ds_codes_removed(codes::WIDESCREEN)];
    assert_eq!(removed(&fs), said);
}
