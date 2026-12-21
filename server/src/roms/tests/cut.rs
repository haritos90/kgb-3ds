//! What the scan's limit of 300 games leaves out.

use super::*;
use crate::titles::rows::{self, Section};

/// A card of `gba` GBA games and `nes` NES games.
fn games(name: &str, gba_games: usize, nes: usize) -> Scanned {
    let gba_games = (0..gba_games).map(|i| (format!("gba/Game {i:03}.gba"), gba("", "")));
    let nes = (0..nes).map(|i| (format!("roms/nes/Quest {i:02}.nes"), b"NES\x1a".to_vec()));
    let files: Vec<(String, Vec<u8>)> = gba_games.chain(nes).collect();
    let mut files: Vec<(&str, Vec<u8>)> = files.iter().map(|(path, bytes)| (path.as_str(), bytes.clone())).collect();
    files.push(kept());
    let fs = card(name, &files);
    let state = State::new(Settings::default());
    let job = state.begin(JobKind::TitleScan.into(), 0, Reach::Anywhere);
    scan(&fs, &Places::read(&fs), &Scanned::default(), 1, &job.transfer)
}

#[test]
fn the_scan_stops_at_its_limit_older_systems_last_and_says_so() {
    let found = games("cut", 250, 60);
    let retro = found.roms.iter().filter(|rom| matches!(rom.kind, RomKind::Retro(_))).count();
    assert_eq!((found.roms.len(), retro), (300, 50));
    assert_eq!(found.cut, [Shelf::Retro]);
    assert_eq!(rows::cut(&found), [(Section::RetroGames, 50)]);
}

#[test]
fn exactly_three_hundred_games_are_not_a_cut() {
    let found = games("exact", 250, 50);
    assert_eq!((found.roms.len(), found.cut.as_slice()), (300, [].as_slice()));
    assert_eq!(rows::cut(&found), []);
    let found = games("exact-gba", 300, 0);
    assert_eq!((found.roms.len(), found.cut.as_slice()), (300, [].as_slice()));
}

#[test]
fn a_kind_the_limit_left_out_entirely_is_cut_too() {
    let found = games("gba-full", 301, 1);
    // The DS folder comes after the GBA one here.
    assert_eq!((found.roms.len(), found.cut.as_slice()), (300, [Shelf::Gba, Shelf::Ds, Shelf::Retro].as_slice()));
    assert_eq!(rows::cut(&found), [(Section::GbaGames, 300), (Section::DsGames, 0), (Section::RetroGames, 0)]);
    // Only a game past the limit makes a cut.
    let found = games("gba-then-nes", 300, 1);
    assert_eq!(rows::cut(&found), [(Section::RetroGames, 0)]);
}
