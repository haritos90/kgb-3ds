use server::games::Facts;
use server::platform::{Media, Title};
use server::titles::families;
use server::titles::mods::Mods;
use ui::text::Text;

use super::*;
use crate::nav::tests::words;

const GAME: u64 = 0x0004_0000_0005_5D00;

fn family() -> Family {
    let game = Title { id: GAME, media: Some(Media::Sd), size: 2_000_000, ..Title::default() };
    families(vec![game], &Facts::default()).remove(0)
}

fn folder() -> Mods {
    Mods { title: GAME, path: "/luma/titles/0004000000055D00".into(), bytes: 1_100_000 }
}

#[test]
fn a_mods_folder_adds_a_tick_that_starts_off() {
    let sheet = Sheet::new(&family(), None, None, Some(&folder())).unwrap();
    let ticks: Vec<(bool, u64)> = sheet.ticks.iter().map(|tick| (tick.is_on, size(tick))).collect();
    assert_eq!(ticks, [(true, 2_000_000), (false, 1_100_000)]);
    let prompt = sheet.prompt();
    assert_eq!(prompt.choices.len(), 2);
    assert_eq!(prompt.choices[1].label, language::string(Label::UninstallMods));
}

#[test]
fn without_a_mods_folder_one_part_is_asked_plainly() {
    let sheet = Sheet::new(&family(), None, None, None).unwrap();
    assert!(sheet.prompt().choices.is_empty());
}

#[test]
fn the_mods_tick_alone_does_not_keep_the_sheet_open() {
    let mut sheet = Sheet::new(&family(), None, None, Some(&folder())).unwrap();
    assert!(sheet.keep_installed(&[Title { id: GAME, ..Title::default() }]));
    assert!(!sheet.keep_installed(&[]));
}

/// What a game file's question adds of Undo.
fn game_lines(limit: u64, takes_save: bool) -> Vec<String> {
    let save = SaveFile { path: "/roms/nds/saves/Kart.sav".into(), size: 10 };
    let rom = Rom { path: "/roms/nds/Kart.nds".into(), size: 100, save: Some(save), ..Rom::default() };
    let mut sheet = Sheet::of_rom(&rom, None, Some(0), UndoRoom { limit, is_full: false });
    if takes_save {
        sheet.flip(0);
    }
    words(&sheet.prompt()).2.split_off(1)
}

#[test]
fn a_game_files_question_says_whether_undo_keeps_all_that_goes() {
    assert_eq!(game_lines(105, false), ["Undo puts it back"]);
    // The save makes them too large together.
    assert_eq!(game_lines(105, true), ["Undo cannot keep them: no way back"]);
    assert_eq!(game_lines(110, true), ["Undo puts them back"]);
    assert!(game_lines(0, false).is_empty());
}

#[test]
fn a_program_named_by_its_file_keeps_its_ending_and_its_size_in_the_list_of_files() {
    let name = "Harbor Lights - The Keeper of the Northern Road (Rev 12).3dsx";
    let file = HomebrewFile { path: format!("/3ds/Harbor/{name}"), size: 3_600_000, ..HomebrewFile::default() };
    let listed = vec![roms::Removal { path: "/3ds/Harbor/data.bin".into(), size: 10 }];
    let icon = Some(Arc::from(vec![0; 48 * 48]));
    let room = UndoRoom { limit: 0, is_full: false };
    let asked = Sheet::of_program(&file, Taken { listed, ..Taken::default() }, icon, room).prompt().name;
    assert!(asked.contains("12).3dsx") && asked.ends_with("MB") && Text::Body.width(&asked) <= 218, "{asked}");
}
