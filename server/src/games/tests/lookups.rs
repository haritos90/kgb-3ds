//! Rows by title ID, by the index and the table.

use super::*;
use crate::storage::GAMES_INDEX_FILE;

const UNKNOWN: u64 = 0x0004_0000_0FFF_FF00;

#[test]
fn the_index_and_the_table_give_the_same_rows() {
    let (fs, root, catalogue) = indexed("lookup-both", fixture::table().as_bytes());
    let some = (0..fixture::ROWS).filter(|row| row % 11 == 2).map(fixture::id).chain([UNKNOWN]);
    for ids in [TitleIds::new(some), TitleIds::new((0..fixture::ROWS).map(fixture::id)), TitleIds::default()] {
        let by_index = lookup(&fs, Some(&catalogue), &ids).unwrap().unwrap();
        assert_eq!(Some(&by_index), lookup(&fs, None, &ids).unwrap().as_ref());
        assert!(by_index.iter().all(|game| ids.contains(game.id)));
    }
    std::fs::remove_file(on_card(&root, GAMES_FILE)).unwrap();
    assert_eq!(lookup(&fs, Some(&catalogue), &TitleIds::new([fixture::id(1)])).unwrap(), None);
}

#[test]
fn rows_come_in_table_order_each_once() {
    let twice = fixture::table() + &fixture::line(2).replace(&fixture::name(2), "Later Row");
    let (fs, _, catalogue) = indexed("lookup-order", twice.as_bytes());
    let ids = TitleIds::new([fixture::id(9), fixture::id(2), UNKNOWN, fixture::id(9)]);
    for catalogue in [Some(&catalogue), None] {
        let games = lookup(&fs, catalogue, &ids).unwrap().unwrap();
        assert_eq!(games.iter().map(|game| game.id).collect::<Vec<_>>(), [fixture::id(2), fixture::id(9)]);
        assert_eq!(games[0].name, fixture::name(2));
    }
}

#[test]
fn the_table_answers_when_the_index_cannot() {
    let (fs, root, catalogue) = indexed("lookup-broken", fixture::table().as_bytes());
    let ids = TitleIds::new([fixture::id(5), fixture::id(300)]);
    let whole = lookup(&fs, None, &ids).unwrap();
    assert_eq!(whole.as_ref().map(Vec::len), Some(2));
    let index = on_card(&root, GAMES_INDEX_FILE);
    let good = std::fs::read(&index).unwrap();
    for broken in
        [&good[..good.len() - 9], &good[..20], b"KGG3", b"", b"another app's file, long enough to hold a head"]
    {
        std::fs::write(&index, broken).unwrap();
        assert_eq!(lookup(&fs, Some(&catalogue), &ids).unwrap(), whole);
    }
    std::fs::remove_file(&index).unwrap();
    assert_eq!(lookup(&fs, Some(&catalogue), &ids).unwrap(), whole);
    // The table grew since the index was made.
    std::fs::write(&index, &good).unwrap();
    place(&root, (fixture::table() + &fixture::line(400)).as_bytes());
    let late = TitleIds::new([fixture::id(400)]);
    assert_eq!(lookup(&fs, Some(&catalogue), &late).unwrap().unwrap()[0].id, fixture::id(400));
}
