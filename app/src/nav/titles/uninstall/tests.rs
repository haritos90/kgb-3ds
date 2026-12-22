use server::games::Facts;
use server::platform::{Media, Title};
use server::titles::families;
use server::titles::mods::Mods;

use super::*;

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
