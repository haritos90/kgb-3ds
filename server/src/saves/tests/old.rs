//! Backups made before the ID folders stay usable.

use std::sync::atomic::Ordering;

use super::bench::{Bench, bench, bench_named, files, played_save};
use crate::card::dirs;
use crate::lock::LockExt;
use crate::saves::{backups, folder};
use crate::state::{JobEnd, Kind};
use crate::storage::saves::tests::GAME;

const OLD: [(&str, &[u8]); 2] = [("main.sav", b"old"), ("slot/2.sav", b"older")];

/// An old backup in the game's old folder; its path.
fn old(bench: &Bench, stamp: &str) -> String {
    let version = format!("{}/{}/{stamp}", dirs::SAVES, bench.game.folder);
    for (path, bytes) in OLD {
        let at = bench.on_disk(&format!("{version}/{path}"));
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    }
    version
}

fn old_save() -> Vec<(String, Vec<u8>)> {
    OLD.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())).collect()
}

#[test]
fn old_backups_list_after_new_ones_with_their_save_counted_alone() {
    let bench = bench("old-list");
    let version = old(&bench, "20200101-000000");
    let made = bench.back_up().unwrap();
    let listed = backups(&bench.sd, &bench.game);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0], made);
    assert_eq!((listed[1].path.as_str(), listed[1].bytes, listed[1].info.is_none()), (version.as_str(), 8, true));
}

#[test]
fn an_old_backup_restores_after_the_save_is_kept_in_the_new_layout() {
    let bench = bench("old-restore");
    let version = old(&bench, "20200101-000000");
    bench.play();
    bench.shelf.knobs.secure.locked().push(GAME);
    let old = backups(&bench.sd, &bench.game).remove(0);
    assert_eq!(old.path, version);
    let kept = bench.restore(&old).unwrap();
    assert_eq!(bench.save(), old_save());
    assert_eq!(crate::paths::parent(&kept.path), folder(&bench.game));
    assert_eq!(files(&bench.on_disk(&format!("{}/save", kept.path))), played_save());
    assert!(kept.info.is_some_and(|info| info.origin == crate::saves::Origin::BeforeRestore));
    assert_eq!(bench.commits(), 1);
    assert!(bench.shelf.knobs.secure.locked().is_empty());
    assert_eq!(bench.ended(), [(Kind::Restore, JobEnd::Done)]);
    assert_eq!(files(&bench.on_disk(&version)), old_save());
}

#[test]
fn a_failed_write_puts_the_save_back_for_an_old_backup() {
    let bench = bench("old-fails");
    old(&bench, "20200101-000000");
    bench.play();
    *bench.shelf.knobs.creates_left.locked() = Some(1);
    let old = backups(&bench.sd, &bench.game).remove(0);
    assert!(bench.restore(&old).is_err());
    assert_eq!(bench.save(), played_save());
    assert_eq!(bench.commits(), 1);
    assert!(matches!(bench.ended().last(), Some((Kind::Restore, JobEnd::Failed(_)))));
    let logged = bench.logged();
    assert!(logged.iter().any(|line| line == "RESTORE Skyglider: Resort: old save put back"), "{logged:?}");
    assert_eq!(files(&bench.on_disk(&old.path)), old_save());
}

#[test]
fn a_cancelled_restore_of_an_old_backup_puts_the_save_back() {
    let bench = bench("old-cancel");
    old(&bench, "20200101-000000");
    bench.play();
    bench.cancel_on_open(2);
    let old = backups(&bench.sd, &bench.game).remove(0);
    assert!(bench.restore(&old).is_err());
    assert_eq!(bench.save(), played_save());
    assert!(matches!(bench.ended().last(), Some((Kind::Restore, JobEnd::Cancelled))));
    assert!(bench.logged().iter().any(|line| line == "RESTORE Skyglider: Resort: old save put back"));
}

#[test]
fn a_secure_value_left_set_puts_the_save_back_for_an_old_backup() {
    let bench = bench("old-secure");
    old(&bench, "20200101-000000");
    bench.play();
    bench.shelf.knobs.secure.locked().push(GAME);
    bench.shelf.knobs.fails_secure.store(true, Ordering::Relaxed);
    let old = backups(&bench.sd, &bench.game).remove(0);
    assert!(bench.restore(&old).is_err());
    assert_eq!(bench.save(), played_save());
    assert_eq!(bench.commits(), 2);
}

#[test]
fn a_failed_put_back_names_the_copy_kept_for_an_old_backup() {
    let bench = bench("old-stuck");
    old(&bench, "20200101-000000");
    bench.play();
    bench.shelf.knobs.fails_commit.store(true, Ordering::Relaxed);
    let old = backups(&bench.sd, &bench.game).remove(0);
    assert!(bench.restore(&old).is_err());
    let kept = backups(&bench.sd, &bench.game).remove(0);
    assert_eq!(files(&bench.on_disk(&format!("{}/save", kept.path))), played_save());
    let put_back = format!("RESTORE Skyglider: Resort not put back, old save in {}: ", kept.path);
    assert!(bench.logged().iter().any(|line| line.starts_with(&put_back)), "{:?}", bench.logged());
}

#[test]
fn a_game_named_like_a_kind_folder_does_not_list_the_folders_inside() {
    let bench = bench_named("old-reserved", "3ds");
    bench.back_up().unwrap();
    let inside = bench.on_disk(&format!("{}/3ds/20200101-000000/main.sav", dirs::SAVES));
    std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
    std::fs::write(inside, b"x").unwrap();
    assert_eq!(backups(&bench.sd, &bench.game).len(), 1);
}
