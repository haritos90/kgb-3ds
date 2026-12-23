//! Tables placed on the card.

use super::*;
use crate::homebrew::check as homebrew;
use crate::homebrew::signed::IMPORT_DIR;
use crate::homebrew::tests::swapped::Swapped;
use crate::homebrew::tests::{app, published};

fn place(root: &Path, name: &str, bytes: &[u8]) {
    let folder = on_card(root, IMPORT_DIR);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), bytes).unwrap();
}

/// Places `table`, its hash and the stand-in's signature.
fn place_table(root: &Path, [name, hash_name]: [&str; 2], table: &[u8]) {
    let hash = hash_file(table);
    place(root, hash_name, &hash);
    place(root, &signature_path(hash_name), &stand_in_signature(&hash));
    place(root, name, table);
}

const GAMES: [&str; 2] = [TABLE.name, TABLE.hash_name];

fn no_network(_: &str, _: &mut Take<'_>) -> Result<Vec<u8>, Failure> {
    Err(FetchError::NoNetwork.into())
}

/// A check without network, and what it warned of.
fn offline(fs: &dyn Fs) -> (Result<Outcome, Failure>, usize) {
    let mut warned = 0;
    let found = check(fs, 60, &stand_in_key(), &Floor::new(), &mut no_network, &job().transfer, &mut |_| warned += 1);
    (found, warned)
}

#[test]
fn a_table_on_the_card_is_taken_without_wifi() {
    let (fs, root) = card("check-import");
    place_table(&root, GAMES, fixture::table().as_bytes());
    assert!(has_import(&fs));
    assert_eq!(offline(&fs), (Ok(Outcome::Imported(fixture::ROWS)), 0));
    let [table, hash, ..] = kept(&root);
    assert_eq!((table, hash), (Some(fixture::table().into()), Some(hash_file(fixture::table().as_bytes()))));
    assert_eq!(KeptGames::read(&fs), KeptGames { checked: 60, games: fixture::ROWS, needs_index: false });
    assert!(!has_import(&fs) && !on_card(&root, IMPORT_DIR).exists());
    assert_eq!(offline(&fs), (Err(Failure::NoWifi), 0));
}

#[test]
fn both_tables_are_taken_and_the_folder_goes_once_empty() {
    let (fs, root) = card("check-import-both");
    place_table(&root, GAMES, fixture::table().as_bytes());
    place_table(&root, ["homebrew.tsv", "homebrew.sha256"], published(&[app("Paddle", "v1", "")]).as_bytes());
    let apps =
        homebrew::check(&fs, 60, &stand_in_key(), &Floor::new(), &mut no_network, &mut |_| panic!("signed and whole"));
    assert_eq!(apps, Ok(Outcome::Imported(1)));
    assert!(has_import(&fs), "the games table still waits");
    assert_eq!(offline(&fs), (Ok(Outcome::Imported(fixture::ROWS)), 0));
    assert!(!on_card(&root, IMPORT_DIR).exists());
    let both = (homebrew::last_checked(&fs), KeptGames::read(&fs).checked);
    assert_eq!(both, (60, 60));
}

#[test]
fn a_table_swapped_while_it_is_checked_is_never_kept() {
    let table = fixture::table();
    let part = crate::card::part_path(GAMES_FILE);
    // Where the network writes, then where only the app does.
    for (path, is_kept) in [(format!("{IMPORT_DIR}/games.tsv"), true), (part, false)] {
        let (fs, root) = card("check-import-swapped");
        place_table(&root, GAMES, table.as_bytes());
        let fs = Swapped::new(fs, TABLE, on_card(&root, &path), grown().into_bytes());
        let ended = if is_kept { (Ok(Outcome::Imported(fixture::ROWS)), 0) } else { (Err(Failure::NoWifi), 1) };
        assert_eq!(offline(&fs), ended, "{path}");
        assert_eq!(kept(&root)[0], is_kept.then(|| table.clone().into_bytes()), "{path}");
        assert!(!has_part(&root), "{path}");
    }
}

#[test]
fn a_refused_table_is_set_aside_and_told_once() {
    let (fs, root) = card("check-import-bad");
    let table = fixture::table();
    let hash = hash_file(table.as_bytes());
    let headless = b"title\tname\n";
    let changes: [&dyn Fn(); 4] = [
        &|| place(&root, "games.tsv", &table.as_bytes()[1..]),
        &|| place(&root, "games.sha256.sig", &stand_in_signature(b"another")),
        &|| std::fs::remove_file(on_card(&root, IMPORT_DIR).join("games.sha256.sig")).unwrap(),
        &|| place_table(&root, GAMES, headless),
    ];
    for change in changes {
        place_table(&root, GAMES, table.as_bytes());
        change();
        assert_eq!(offline(&fs), (Err(Failure::NoWifi), 1));
        assert!(!has_import(&fs) && kept(&root) == [const { None }; 5] && !has_part(&root));
        assert!(on_card(&root, IMPORT_DIR).join("games.tsv.refused").exists());
        assert_eq!(offline(&fs), (Err(Failure::NoWifi), 0));
    }
    place_table(&root, GAMES, &table.as_bytes()[1..]);
    place(&root, "games.sha256", &hash);
    let mut site = Site::publishing(&grown());
    let mut get = |address: &str, take: &mut Take<'_>| site.get(address, take, &job().transfer);
    let found = check(&fs, 60, &stand_in_key(), &Floor::new(), &mut get, &job().transfer, &mut |_| {});
    assert_eq!(found, Ok(Outcome::Updated(fixture::ROWS + 1)));
    assert!(!has_import(&fs));
}

#[test]
fn an_import_cancelled_midway_stays_and_asks_nothing() {
    let (fs, root) = card("check-import-cancel");
    place_table(&root, GAMES, fixture::table().as_bytes());
    let active = job();
    active.transfer.cancel();
    let mut get = |_: &str, _: &mut Take<'_>| -> Result<Vec<u8>, Failure> { panic!("asked after a cancel") };
    let found =
        check(&fs, 60, &stand_in_key(), &Floor::new(), &mut get, &active.transfer, &mut |_| panic!("not refused"));
    assert_eq!(found, Err(Failure::Unreachable(Fault::cancelled())));
    assert!(has_import(&fs) && kept(&root) == [const { None }; 5]);
}

#[test]
fn a_table_whose_check_was_cut_off_waits_again_after_a_start() {
    let (fs, root) = card("check-import-cut");
    place_table(&root, GAMES, fixture::table().as_bytes());
    let part = on_card(&root, &crate::card::part_path(GAMES_FILE));
    std::fs::rename(on_card(&root, IMPORT_DIR).join(TABLE.name), &part).unwrap();
    assert_eq!(KeptGames::read(&fs), KeptGames::default());
    assert!(has_import(&fs) && !part.exists());
    assert_eq!(offline(&fs), (Ok(Outcome::Imported(fixture::ROWS)), 0));
}
