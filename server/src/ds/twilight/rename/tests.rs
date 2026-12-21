use std::path::{Path, PathBuf};

use super::*;
use crate::host::HostFs;

const GAME: &str = "/roms/nds/Dash \u{1F3CE} Kart.nds";
const SAVE: &str = "/roms/nds/saves/Dash \u{1F3CE} Kart.sav";
const SETTINGS: &str = "/_nds/TWiLightMenu/gamesettings/Dash \u{1F3CE} Kart.nds.ini";
const BOX_ART: &str = "/_nds/TWiLightMenu/boxart/Dash \u{1F3CE} Kart.nds.png";

/// A card holding `files`, each its own path as text.
fn card(name: &str, files: &[&str]) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/rename-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    for path in files {
        let at = root.join(&path[1..]);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, path).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    (root.clone(), HostFs::new(&root).unwrap())
}

/// The file at `path`: the path it was made at.
fn held(root: &Path, path: &str) -> Option<String> {
    std::fs::read_to_string(root.join(&path[1..])).ok()
}

fn pairs(moves: &[(&str, &str)]) -> Vec<(String, String)> {
    moves.iter().map(|(from, to)| ((*from).into(), (*to).into())).collect()
}

#[test]
fn unreadable_letters_go_and_the_blanks_they_leave_close_up() {
    assert_eq!(readable_name("Dash \u{1F3CE} Kart.nds", "X"), "Dash Kart.nds");
    assert_eq!(readable_name("Dash\u{1F3CE}Kart.nds", "X"), "DashKart.nds");
    assert_eq!(readable_name("Kart\u{1F3CE}.nds", "X"), "Kart.nds");
    assert_eq!(readable_name("Dash  Kart\t.nds ", "X"), "Dash  Kart.nds");
    assert_eq!(readable_name("\u{1F3CE}.nds", "DASH KART"), "DASH KART.nds");
    // Letters within 16 bits are read as they are.
    assert_eq!(readable_name("Caf\u{E9} \u{1F3CE}.nds", "X"), "Caf\u{E9}.nds");
}

#[test]
fn saves_are_named_as_twilight_menu_names_them() {
    assert_eq!(save_name("Dash Kart.nds", 0), "Dash Kart.sav");
    assert_eq!(save_name("Dash Kart.nds", 3), "Dash Kart.sav3");
    // Every copy of the ending is swapped, like `replaceAll`.
    assert_eq!(save_name("a.nds.nds", 0), "a.sav.sav");
    assert_eq!(save_name("game", 0), "game.sav");
}

#[test]
fn the_game_and_what_belongs_to_it_are_renamed_together() {
    let slot = "/roms/nds/saves/Dash \u{1F3CE} Kart.sav2";
    let other = "/roms/nds/Other.nds";
    let (root, fs) = card("together", &[GAME, SAVE, slot, SETTINGS, BOX_ART, other]);
    let rename = plan_into(&fs, GAME, Some("/roms/nds")).unwrap();
    let expected = [
        (SAVE, "/roms/nds/saves/Dash Kart.sav"),
        (slot, "/roms/nds/saves/Dash Kart.sav2"),
        (SETTINGS, "/_nds/TWiLightMenu/gamesettings/Dash Kart.nds.ini"),
        (BOX_ART, "/_nds/TWiLightMenu/boxart/Dash Kart.nds.png"),
        (GAME, "/roms/nds/Dash Kart.nds"),
    ];
    assert_eq!(rename.moves, pairs(&expected));
    assert_eq!((rename.name(), rename.folder.as_deref()), ("Dash Kart.nds", None));
    assert_eq!(rename.kinds, [Kind::Save, Kind::Settings, Kind::BoxArt]);
    rename.apply(&fs).unwrap();
    for (from, to) in expected {
        assert_eq!((held(&root, from), held(&root, to)), (None, Some(from.to_string())));
    }
    assert_eq!(held(&root, other).as_deref(), Some(other));
}

#[test]
fn a_taken_name_of_the_game_or_its_save_takes_a_number() {
    let (_, fs) = card("taken", &[GAME, "/roms/nds/Dash Kart.nds"]);
    assert_eq!(plan_into(&fs, GAME, None).unwrap().name(), "Dash Kart (2).nds");
    let (_, fs) = card("save-taken", &[GAME, SAVE, "/roms/nds/saves/Dash Kart.sav"]);
    let rename = plan_into(&fs, GAME, None).unwrap();
    assert_eq!(rename.moves[0].1, "/roms/nds/saves/Dash Kart (2).sav");
    assert_eq!(rename.name(), "Dash Kart (2).nds");
}

#[test]
fn a_game_in_an_unreadable_folder_moves_to_the_ds_games_folder() {
    let game = "/roms/\u{1F3CE}/Race.nds";
    let save = "/roms/\u{1F3CE}/saves/Race.sav";
    let settings = "/_nds/TWiLightMenu/gamesettings/Race.nds.ini";
    let (root, fs) = card("folder", &[game, save, settings]);
    let rename = plan_into(&fs, game, Some("/roms/nds")).unwrap();
    // Files found by the name alone keep it.
    let expected = [(save, "/roms/nds/saves/Race.sav"), (game, "/roms/nds/Race.nds")];
    assert_eq!(rename.moves, pairs(&expected));
    assert_eq!((rename.folder.as_deref(), rename.kinds.as_slice()), (Some("/roms/nds"), [Kind::Save].as_slice()));
    rename.apply(&fs).unwrap();
    assert_eq!(held(&root, "/roms/nds/saves/Race.sav").as_deref(), Some(save));
    assert_eq!(held(&root, settings).as_deref(), Some(settings));
    // With no readable folder to go to, it is refused.
    let (_, fs) = card("nowhere", &[game]);
    assert_eq!(plan_into(&fs, game, Some("/\u{1F3CE}")), Err(Failure::GamePathUnwritable));
    assert_eq!(plan_into(&fs, game, None), Err(Failure::GamePathUnwritable));
}

#[test]
fn a_failure_turns_back_what_was_already_renamed() {
    let (root, fs) = card("turned-back", &[GAME, SAVE, SETTINGS]);
    let rename = plan_into(&fs, GAME, None).unwrap();
    std::fs::remove_file(root.join(&GAME[1..])).unwrap();
    let stuck = rename.apply(&fs).unwrap_err();
    assert_eq!((stuck.path.as_str(), stuck.left.len()), (GAME, 0));
    assert_eq!((held(&root, SAVE).as_deref(), held(&root, SETTINGS).as_deref()), (Some(SAVE), Some(SETTINGS)));
    assert_eq!(held(&root, "/roms/nds/saves/Dash Kart.sav"), None);
}

#[test]
fn an_empty_name_takes_the_headers_title() {
    let game = "/roms/nds/\u{1F3CE}.nds";
    let (root, fs) = card("header", &[game]);
    let mut header = vec![0u8; 0x200];
    header[..9].copy_from_slice(b"DASH KART");
    header[12..16].copy_from_slice(b"ADKE");
    std::fs::write(root.join(&game[1..]), &header).unwrap();
    assert_eq!(plan_into(&fs, game, None).unwrap().name(), "DASH KART.nds");
    header[..12].fill(0);
    std::fs::write(root.join(&game[1..]), &header).unwrap();
    assert_eq!(plan_into(&fs, game, None).unwrap().name(), "ADKE.nds");
}

#[test]
fn no_move_starts_or_ends_in_the_undo_space() {
    let kept = format!("{}/4/\u{1F3CE}/Race.nds", card::dirs::UNDO);
    let (root, fs) = card("undo", &[&kept, "/roms/\u{1F3CE}/Race.nds"]);
    assert_eq!(plan_into(&fs, &kept, Some("/roms/nds")), Err(Failure::UndoPrivate));
    let into = format!("{}/4", card::dirs::UNDO);
    assert_eq!(plan_into(&fs, "/roms/\u{1F3CE}/Race.nds", Some(&into)), Err(Failure::UndoPrivate));
    assert_eq!(held(&root, &kept).as_deref(), Some(kept.as_str()));
}
