use std::path::PathBuf;

use super::*;
use crate::config::Settings;
use crate::host::HostFs;
use crate::roms::places::tests::{sample, table};
use crate::storage::RELEASES_FILE;

/// The kept table, as a card file.
fn kept() -> (&'static str, Vec<u8>) {
    (&RELEASES_FILE[1..], table().into_bytes())
}

/// A header whose unit code is `unit`.
fn header(unit: u8) -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[UNIT_CODE_AT as usize] = unit;
    bytes
}

fn card(name: &str, files: &[(&str, Vec<u8>)]) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/ds-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    for (path, bytes) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    (root.clone(), HostFs::new(&root).unwrap())
}

#[test]
fn names_suggest_a_folder_and_folders_hold_their_insides() {
    let by_name = ["Game.NDS", "Tool.srl", "Ware.dsi", "Game.sav", "Game.gba", "x.3dsx"].map(Folder::by_name);
    let games = [Some(Folder::Games), Some(Folder::Games), Some(Folder::DsiWare)];
    let expected = [games.as_slice(), &[Some(Folder::GameSaves), Some(Folder::GbaGames), None]].concat();
    assert_eq!(by_name.as_slice(), expected);
    assert!(holds("/roms/nds", "/roms/nds") && holds("/roms/nds", "/roms/nds/Action"));
    assert!(!holds("/roms/nds", "/roms/ndsx") && !holds("/roms/nds/saves", "/roms/nds"));
    let (_, fs) = card("names", &[]);
    let places = sample(&fs);
    assert_eq!(Folder::DsiWareSaves.path(&places).as_deref(), Some("/roms/dsi/saves"));
    assert_eq!(Folder::GbaGames.path(&places).as_deref(), Some("/gba"));
    assert_eq!(Folder::GbaSaves.path(&places).as_deref(), Some("/3ds/open_agb_firm/saves"));
    assert_eq!(Folder::Games.path(&Places::default()), None);
    assert!(is_placed("a.sav") && is_placed("a.nds") && is_placed("a.GBA") && !is_placed("a.3dsx"));
}

#[test]
fn the_header_tells_dsiware_from_games() {
    let files = [
        ("in/Game.nds", header(0x02)),
        ("in/Ware.nds", header(DSI_ONLY)),
        ("in/Tiny.nds", b"NDS".to_vec()),
        ("in/Named.dsi", Vec::new()),
        ("in/notes.txt", Vec::new()),
    ];
    let (_, fs) = card("header", &files);
    let folder = |name: &str| folder_of(&fs, &sample(&fs), &format!("/in/{name}")).unwrap();
    assert_eq!(folder("Game.nds"), Some(Folder::Games));
    assert_eq!(folder("Ware.nds"), Some(Folder::DsiWare));
    assert_eq!(folder("Tiny.nds"), Some(Folder::Games));
    assert_eq!(folder("Named.dsi"), Some(Folder::DsiWare));
    assert_eq!(folder("notes.txt"), None);
    assert!(folder_of(&fs, &sample(&fs), "/in/Missing.nds").is_err());
}

#[test]
fn a_save_follows_its_game() {
    let files = [
        ("in/Ware.nds", header(DSI_ONLY)),
        ("in/Ware.sav", Vec::new()),
        ("in/Lone.sav", Vec::new()),
        ("in/Kept.sav", Vec::new()),
        ("in/Placed.sav", Vec::new()),
        ("roms/dsi/Kept.dsi", Vec::new()),
        ("roms/nds/Placed.nds", header(0)),
    ];
    let (_, fs) = card("saves", &files);
    let folder = |name: &str| folder_of(&fs, &sample(&fs), &format!("/in/{name}")).unwrap();
    assert_eq!(folder("Ware.sav"), Some(Folder::DsiWareSaves));
    assert_eq!(folder("Kept.sav"), Some(Folder::DsiWareSaves));
    assert_eq!(folder("Placed.sav"), Some(Folder::GameSaves));
    assert_eq!(folder("Lone.sav"), None);
}

#[test]
fn a_gba_save_follows_open_agb_firms_rule() {
    let files = [
        ("in/Race.gba", b"GBA".to_vec()),
        ("in/Race.sav", Vec::new()),
        ("in/Placed.sav", Vec::new()),
        ("gba/Placed.gba", b"GBA".to_vec()),
        kept(),
    ];
    let (root, fs) = card("gba-saves", &files);
    assert_eq!(folder_of(&fs, &sample(&fs), "/in/Race.sav").unwrap(), Some(Folder::GbaSaves));
    assert_eq!(target_of(&fs, "/in/Placed.sav").unwrap().as_deref(), Some("/3ds/open_agb_firm/saves"));
    std::fs::create_dir_all(root.join("3ds/open_agb_firm")).unwrap();
    std::fs::write(root.join("3ds/open_agb_firm/config.ini"), "[general]\nuseSavesFolder=false\n").unwrap();
    assert_eq!(target_of(&fs, "/in/Race.sav").unwrap().as_deref(), Some("/gba"));
}

#[test]
fn without_the_table_games_have_no_folder() {
    let (_, fs) = card("no-table", &[("in/Game.nds", header(0)), ("in/Race.gba", b"GBA".to_vec())]);
    assert_eq!(target_of(&fs, "/in/Game.nds").unwrap(), None);
    assert_eq!(target_of(&fs, "/in/Race.gba").unwrap(), None);
    let state = State::new(Settings::default());
    copy_to_folder(&fs, &state, "/in/Game.nds");
    assert!(state.transfers().is_empty() && state.finished().is_empty());
}

#[test]
fn copies_into_a_folder_made_for_it_and_keeps_what_is_there() {
    let files =
        [("in/Ware.nds", header(DSI_ONLY)), ("in/Game.nds", header(0)), ("roms/nds/Game.nds", b"old".to_vec()), kept()];
    let (root, fs) = card("copy", &files);
    let state = State::new(Settings::default());
    copy_to_folder(&fs, &state, "/in/Ware.nds");
    assert_eq!(std::fs::read(root.join("roms/dsi/Ware.nds")).unwrap(), header(DSI_ONLY));
    copy_to_folder(&fs, &state, "/in/Game.nds");
    assert_eq!(std::fs::read(root.join("roms/nds/Game.nds")).unwrap(), b"old");
    let failed =
        state.with_log_since(0, |mut fresh| fresh.lines.any(|line| line.kind() == crate::message::Kind::Error));
    assert!(failed && root.join("in/Game.nds").exists());
    // Files already in place, or not game files, stay.
    copy_to_folder(&fs, &state, "/roms/dsi/Ware.nds");
    copy_to_folder(&fs, &state, "/in/missing.txt");
    assert!(state.transfers().is_empty());
}

#[test]
fn copies_go_where_the_launchers_files_say() {
    let files = [
        ("in/Game.nds", header(0)),
        ("in/Race.gba", b"gba".to_vec()),
        ("_nds/TWiLightMenu/settings.ini", b"[SRLOADER]\nROM_FOLDER = sd:/Games/DS\n".to_vec()),
        ("3ds/open_agb_firm/lastdir.txt", b"sdmc:/Games/GBA\0".to_vec()),
        kept(),
    ];
    let (root, fs) = card("places", &files);
    assert_eq!(target_of(&fs, "/in/Race.gba").unwrap().as_deref(), Some("/Games/GBA"));
    let state = State::new(Settings::default());
    copy_to_folder(&fs, &state, "/in/Game.nds");
    copy_to_folder(&fs, &state, "/in/Race.gba");
    assert_eq!(std::fs::read(root.join("Games/DS/Game.nds")).unwrap(), header(0));
    assert_eq!(std::fs::read(root.join("Games/GBA/Race.gba")).unwrap(), b"gba");
    copy_to_folder(&fs, &state, "/Games/GBA/Race.gba");
    assert!(state.transfers().is_empty());
}
