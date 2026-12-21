//! Old folders move to the ID folders by rename alone.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::bench::files;
use super::faulty::{Faulty, Op};
use crate::card::dirs;
use crate::host::HostFs;
use crate::saves::{Left, Migration, backups, migrate};
use crate::storage::saves::tests::{GAME, OTHER, Shelf, game};
use crate::storage::saves::{Game, games};

const THIRD: u64 = 0x0004_0000_0009_1100;
const STAMP: &str = "20200101-000000";

/// A card and the games installed, under a fresh folder.
struct Card {
    shelf: Shelf,
    games: Vec<Game>,
}

fn card(name: &str, titles: &[(u64, &str)]) -> Card {
    let titles = titles.iter().map(|(id, name)| game(*id, name)).collect();
    let shelf = Shelf::new(&format!("migrate-{name}"), titles);
    let games = games(&shelf.titles);
    Card { shelf, games }
}

impl Card {
    fn sd(&self) -> HostFs {
        HostFs::new(self.shelf.root.join("sd")).unwrap()
    }

    fn faulty(&self) -> Faulty {
        Faulty::new(self.sd())
    }

    /// An old backup of one file, in the folder `name`.
    fn old(&self, name: &str, text: &str) -> String {
        let folder = format!("{}/{name}/{STAMP}", dirs::SAVES);
        let at = self.shelf.root.join("sd").join(folder.trim_start_matches('/')).join("main.sav");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
        format!("{}/{name}", dirs::SAVES)
    }

    fn at(&self, path: &str) -> std::path::PathBuf {
        self.shelf.root.join("sd").join(path.trim_start_matches('/'))
    }

    /// Everything below the saves root, by path and bytes.
    fn tree(&self) -> Vec<(String, Vec<u8>)> {
        let root = self.at(dirs::SAVES);
        if root.is_dir() { files(&root) } else { Vec::new() }
    }
}

fn target(id: u64, name: &str) -> String {
    format!("{}/3ds/{id:016X} {name}", dirs::SAVES)
}

#[test]
fn each_old_folder_becomes_its_games_folder_by_id() {
    let card = card("each", &[(GAME, "Skyglider Resort"), (OTHER, "Harbor Quest")]);
    let first = card.old("Skyglider Resort", "one");
    let second = card.old("Harbor Quest", "two");
    let moved = migrate(&card.sd(), &card.games);
    let (one, two) = (target(GAME, "Skyglider Resort"), target(OTHER, "Harbor Quest"));
    assert_eq!(
        moved,
        Migration { moved: vec![(first.clone(), one.clone()), (second.clone(), two.clone())], left: vec![] }
    );
    assert_eq!(std::fs::read(card.at(&format!("{one}/{STAMP}/main.sav"))).unwrap(), b"one");
    assert_eq!(std::fs::read(card.at(&format!("{two}/{STAMP}/main.sav"))).unwrap(), b"two");
    assert!(!card.at(&first).exists() && !card.at(&second).exists());
    let listed = backups(&card.sd(), &card.games[0]);
    assert_eq!(listed.iter().map(|backup| backup.path.clone()).collect::<Vec<_>>(), [format!("{one}/{STAMP}")]);
}

#[test]
fn a_move_is_a_rename_and_never_a_copy() {
    let card = card("rename", &[(GAME, "Skyglider Resort")]);
    card.old("Skyglider Resort", "one");
    let faulty = card.faulty();
    let touched = Arc::new(AtomicUsize::new(0));
    for op in [Op::Create, Op::Open, Op::RemoveFile, Op::RemoveDir] {
        let touched = touched.clone();
        faulty.on(op, "", move || {
            touched.fetch_add(1, Ordering::Relaxed);
        });
    }
    assert_eq!(migrate(&faulty, &card.games).moved.len(), 1);
    assert_eq!(touched.load(Ordering::Relaxed), 0);
}

#[test]
fn two_games_with_one_name_each_take_their_own_folder() {
    let card = card("twins", &[(GAME, "Twin Quest"), (OTHER, "Twin Quest")]);
    let tagged = |id: u64| format!("Twin Quest ({id:016X})");
    card.old(&tagged(GAME), "mine");
    card.old(&tagged(OTHER), "yours");
    let alone = card.old("Twin Quest", "nobody's");
    let result = migrate(&card.sd(), &card.games);
    assert_eq!(result.moved.len(), 2);
    assert!(result.left.is_empty());
    let read = |id: u64| std::fs::read(card.at(&format!("{}/{STAMP}/main.sav", target(id, "Twin Quest")))).unwrap();
    assert_eq!((read(GAME), read(OTHER)), (b"mine".to_vec(), b"yours".to_vec()));
    assert_eq!(std::fs::read(card.at(&format!("{alone}/{STAMP}/main.sav"))).unwrap(), b"nobody's");
}

#[test]
fn a_folder_that_matches_no_installed_game_stays() {
    let card = card("unmatched", &[(GAME, "Skyglider Resort")]);
    let gone = card.old("Removed Game", "keep me");
    let before = card.tree();
    assert_eq!(migrate(&card.sd(), &[]), Migration::default());
    assert_eq!(card.tree(), before);
    assert!(card.at(&gone).is_dir());
    assert!(!card.at(&format!("{}/3ds", dirs::SAVES)).exists());
}

#[test]
fn an_existing_target_leaves_the_old_folder_as_it_was_and_the_others_move() {
    let card = card("taken", &[(GAME, "Skyglider Resort"), (OTHER, "Harbor Quest")]);
    let old = card.old("Skyglider Resort", "old");
    card.old("Harbor Quest", "two");
    let there = target(GAME, "Skyglider Resort");
    std::fs::create_dir_all(card.at(&format!("{there}/20300101-000000"))).unwrap();
    std::fs::write(card.at(&format!("{there}/20300101-000000/main.sav")), "newer").unwrap();
    let before = files(&card.at(&old));
    let result = migrate(&card.sd(), &card.games);
    assert_eq!(result.left, [(old.clone(), Left::Taken)]);
    assert_eq!(result.moved.len(), 1);
    assert_eq!(files(&card.at(&old)), before);
    assert_eq!(std::fs::read(card.at(&format!("{there}/20300101-000000/main.sav"))).unwrap(), b"newer");
    assert!(!card.at(&format!("{there}/{STAMP}")).exists());
}

#[test]
fn a_target_under_another_spelling_of_the_name_counts_as_taken() {
    let card = card("spelled", &[(GAME, "Skyglider Resort")]);
    let old = card.old("Skyglider Resort", "old");
    std::fs::create_dir_all(card.at(&format!("{}/3ds/{GAME:016X} Old Name", dirs::SAVES))).unwrap();
    assert_eq!(migrate(&card.sd(), &card.games).left, [(old, Left::Taken)]);
}

#[test]
fn a_failure_in_the_middle_leaves_that_folder_whole_and_the_others_move() {
    let card = card("middle", &[(GAME, "Alpha"), (OTHER, "Bravo"), (THIRD, "Charlie")]);
    let (alpha, bravo, charlie) = (card.old("Alpha", "a"), card.old("Bravo", "b"), card.old("Charlie", "c"));
    let before = files(&card.at(&bravo));
    let faulty = card.faulty();
    faulty.fail(Op::Rename, "/Bravo");
    let result = migrate(&faulty, &card.games);
    assert_eq!(result.moved.len(), 2);
    assert_eq!(result.left, [(bravo.clone(), Left::Failed(io::ErrorKind::PermissionDenied))]);
    assert_eq!(files(&card.at(&bravo)), before);
    assert!(!card.at(&alpha).exists() && !card.at(&charlie).exists());
    // A later run finishes the one that failed.
    let later = migrate(&card.sd(), &card.games);
    assert_eq!((later.moved.len(), later.left.len()), (1, 0));
    assert!(!card.at(&bravo).exists());
    assert_eq!(std::fs::read(card.at(&format!("{}/{STAMP}/main.sav", target(OTHER, "Bravo")))).unwrap(), b"b");
}

#[test]
fn a_card_that_cannot_make_the_new_folder_moves_nothing() {
    let card = card("no-root", &[(GAME, "Alpha"), (OTHER, "Bravo")]);
    card.old("Alpha", "a");
    card.old("Bravo", "b");
    let before = card.tree();
    let faulty = card.faulty();
    faulty.fail(Op::Mkdir, "/3ds");
    let result = migrate(&faulty, &card.games);
    assert!(result.moved.is_empty());
    assert_eq!(result.left.len(), 2);
    assert!(result.left.iter().all(|(_, left)| *left == Left::Failed(io::ErrorKind::PermissionDenied)));
    assert_eq!(card.tree(), before);
}

#[test]
fn a_second_run_changes_nothing() {
    let card = card("twice", &[(GAME, "Alpha"), (OTHER, "Bravo")]);
    card.old("Alpha", "a");
    card.old("Bravo", "b");
    assert_eq!(migrate(&card.sd(), &card.games).moved.len(), 2);
    let after = card.tree();
    assert_eq!(migrate(&card.sd(), &card.games), Migration::default());
    assert_eq!(card.tree(), after);
}

#[test]
fn a_folder_with_other_files_stays_where_it_is() {
    let card = card("foreign", &[(GAME, "Alpha"), (OTHER, "Bravo")]);
    let alpha = card.old("Alpha", "a");
    std::fs::write(card.at(&format!("{alpha}/notes.txt")), "mine").unwrap();
    let bravo = card.old("Bravo", "b");
    std::fs::write(card.at(&format!("{bravo}/.DS_Store")), "junk").unwrap();
    std::fs::create_dir_all(card.at(&format!("{bravo}/.20200102-000000"))).unwrap();
    let result = migrate(&card.sd(), &card.games);
    assert_eq!(result.left, [(alpha.clone(), Left::Foreign)]);
    assert_eq!(result.moved.len(), 1);
    assert_eq!(std::fs::read(card.at(&format!("{alpha}/notes.txt"))).unwrap(), b"mine");
    assert!(card.at(&format!("{}/.DS_Store", target(OTHER, "Bravo"))).is_file());
}

#[test]
fn a_game_named_like_a_kind_folder_leaves_the_new_root_alone() {
    let card = card("reserved", &[(GAME, "3ds"), (OTHER, "Bravo")]);
    card.old("Bravo", "b");
    let root = format!("{}/3ds", dirs::SAVES);
    std::fs::create_dir_all(card.at(&format!("{root}/{GAME:016X} 3ds/{STAMP}"))).unwrap();
    let result = migrate(&card.sd(), &card.games);
    assert_eq!(result.moved.len(), 1);
    assert!(result.left.is_empty());
    assert!(card.at(&format!("{root}/{GAME:016X} 3ds/{STAMP}")).is_dir());
}
