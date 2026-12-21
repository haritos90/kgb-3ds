//! The newest versions stay and the oldest beyond them go.

use super::bench::{Bench, bench, files, first_save};
use super::faulty::Op;
use crate::card::dirs;
use crate::saves::{Backup, Made, Options, Origin, backups, delete_backup, folder, keep_forever, prune, unkeep};
use crate::state::{JobEnd, Kind};
use crate::storage::saves::tests::GAME;

/// `count` backups by hand, none removed; oldest first.
fn make(bench: &Bench, count: usize) -> Vec<Backup> {
    (0..count).map(|_| bench.back_up_as(&Options::manual()).unwrap().into_backup()).collect()
}

fn seqs(bench: &Bench) -> Vec<u64> {
    backups(&bench.sd, &bench.game).iter().filter_map(|backup| backup.info.as_ref().map(|info| info.seq)).collect()
}

fn keeping(keep: usize) -> Options<'static> {
    Options { keep: Some(keep), ..Options::manual() }
}

#[test]
fn a_backup_removes_the_oldest_beyond_the_newest_few() {
    let bench = bench("keep-newest");
    make(&bench, 3);
    bench.back_up_as(&keeping(3)).unwrap();
    assert_eq!(seqs(&bench), [4, 3, 2]);
    assert_eq!(bench.folder_names().len(), 3);
}

#[test]
fn fifteen_manual_backups_leave_fifteen_versions() {
    let bench = bench("keep-all");
    for round in 0..15u8 {
        bench.shelf.fill(GAME, &[("main.sav", &[round; 4])]);
        bench.back_up().unwrap();
    }
    assert_eq!(seqs(&bench), (1..=15).rev().collect::<Vec<u64>>());
    assert_eq!(bench.folder_names().len(), 15);
}

#[test]
fn a_restore_copy_and_automatic_backups_remove_nothing_either() {
    let bench = bench("keep-all-origins");
    let made = make(&bench, 11);
    bench.shelf.fill(GAME, &[("main.sav", b"auto")]);
    let automatic = Options { origin: Origin::Auto, ..Options::manual() };
    assert!(matches!(bench.back_up_as(&automatic).unwrap(), Made::New(_)));
    bench.restore(&made[0]).unwrap();
    assert_eq!(seqs(&bench), (1..=13).rev().collect::<Vec<u64>>());
}

#[test]
fn versions_kept_forever_stay_beyond_the_newest_few() {
    let bench = bench("keep-forever");
    let made = make(&bench, 5);
    keep_forever(&bench.sd, &made[0]).unwrap();
    bench.back_up_as(&keeping(2)).unwrap();
    assert_eq!(seqs(&bench), [6, 5, 1]);
}

#[test]
fn a_version_let_go_is_removed_by_the_next_clean_up() {
    let bench = bench("keep-unkeep");
    let made = make(&bench, 3);
    let kept = keep_forever(&bench.sd, &made[0]).unwrap();
    assert_eq!(prune(&bench.sd, &bench.state, &bench.game, 1), 1);
    assert_eq!(seqs(&bench), [3, 1]);
    unkeep(&bench.sd, &kept).unwrap();
    assert_eq!(prune(&bench.sd, &bench.state, &bench.game, 1), 1);
    assert_eq!(seqs(&bench), [3]);
}

#[test]
fn the_newest_version_is_never_removed() {
    let bench = bench("keep-zero");
    make(&bench, 3);
    assert_eq!(prune(&bench.sd, &bench.state, &bench.game, 0), 2);
    assert_eq!(seqs(&bench), [3]);
}

#[test]
fn old_versions_and_unreadable_notes_are_never_removed() {
    let bench = bench("keep-old");
    let made = make(&bench, 4);
    let old = bench.on_disk(&format!("{}/20200101-000000/main.sav", folder(&bench.game)));
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(old, b"old").unwrap();
    std::fs::write(bench.on_disk(&format!("{}/backup.ini", made[1].path)), b"garbage").unwrap();
    assert_eq!(prune(&bench.sd, &bench.state, &bench.game, 1), 2);
    let listed = backups(&bench.sd, &bench.game);
    let left: Vec<&str> = listed.iter().map(Backup::name).collect();
    assert_eq!(left.len(), 3, "{left:?}");
    assert!(left.contains(&"20200101-000000"));
    assert!(left.contains(&made[1].name()));
    assert!(left.contains(&made[3].name()));
}

#[test]
fn nothing_goes_before_a_backup_has_succeeded() {
    let bench = bench("keep-first");
    make(&bench, 3);
    bench.cancel_on_open(1);
    assert!(bench.back_up_as(&keeping(1)).is_err());
    assert_eq!(seqs(&bench), [3, 2, 1]);
    assert_eq!(bench.folder_names().len(), 3);
}

#[test]
fn a_dropped_copy_removes_nothing() {
    let bench = bench("keep-same");
    make(&bench, 3);
    let options = Options { origin: Origin::Auto, keep: Some(1), ..Options::manual() };
    assert!(matches!(bench.back_up_as(&options).unwrap(), Made::Same(_)));
    assert_eq!(seqs(&bench), [3, 2, 1]);
}

#[test]
fn the_copy_made_before_a_restore_counts_like_any_other() {
    let bench = bench("keep-restore");
    let made = make(&bench, 3);
    bench.play();
    let before = bench.restore(&made[0]).unwrap();
    assert_eq!(seqs(&bench), [4, 3, 2, 1]);
    bench.back_up_as(&keeping(3)).unwrap();
    assert_eq!(seqs(&bench), [5, 4, 3]);
    assert!(backups(&bench.sd, &bench.game).iter().any(|backup| backup.path == before.path));
}

#[test]
fn a_removal_that_fails_leaves_that_version_whole_and_the_others_go() {
    let bench = bench("keep-fails");
    let made = make(&bench, 3);
    let faulty = bench.faulty();
    faulty.fail(Op::Rename, &format!("/{}", made[1].name()));
    let kept = bench.back_up_on(&faulty, &keeping(1)).unwrap();
    assert!(matches!(kept, Made::New(_)));
    assert_eq!(seqs(&bench), [4, 2]);
    assert_eq!(files(&bench.on_disk(&format!("{}/save", made[1].path))), first_save());
    let logged = bench.logged();
    assert!(logged.iter().any(|line| line.starts_with(&format!("DELETE {}: ", made[1].name()))), "{logged:?}");
    assert_eq!(bench.ended().last(), Some(&(Kind::Backup, JobEnd::Done)));
}

#[test]
fn a_half_removed_version_is_gone_from_the_list_and_cleaned_at_the_next_backup() {
    let bench = bench("keep-half");
    let made = make(&bench, 2);
    let faulty = bench.faulty();
    faulty.fail(Op::RemoveDir, &format!("/.{}", made[0].name()));
    bench.back_up_on(&faulty, &keeping(1)).unwrap();
    assert_eq!(seqs(&bench), [3]);
    assert!(bench.folder_names().contains(&format!(".{}", made[0].name())));
    bench.back_up_as(&keeping(5)).unwrap();
    assert!(!bench.folder_names().contains(&format!(".{}", made[0].name())));
}

fn notes(bench: &Bench, backup: &Backup) -> String {
    std::fs::read_to_string(bench.on_disk(&format!("{}/backup.ini", backup.path))).unwrap()
}

#[test]
fn marking_changes_one_line_of_the_notes_and_reads_back() {
    let bench = bench("mark-lines");
    let made = make(&bench, 1);
    let before = notes(&bench, &made[0]);
    let marked = keep_forever(&bench.sd, &made[0]).unwrap();
    assert_eq!(notes(&bench, &marked), format!("{before}keep=forever\n"));
    assert!(marked.info.as_ref().is_some_and(|info| info.is_kept));
    assert!(backups(&bench.sd, &bench.game)[0].info.as_ref().is_some_and(|info| info.is_kept));
    let again = keep_forever(&bench.sd, &marked).unwrap();
    assert_eq!(notes(&bench, &again).matches("keep=").count(), 1);
    let freed = unkeep(&bench.sd, &again).unwrap();
    assert_eq!(notes(&bench, &freed), before);
    assert!(!freed.info.unwrap().is_kept);
}

#[test]
fn an_old_version_cannot_be_marked() {
    let bench = bench("mark-old");
    let old = format!("{}/20200101-000000", folder(&bench.game));
    std::fs::create_dir_all(bench.on_disk(&old)).unwrap();
    let listed = backups(&bench.sd, &bench.game).remove(0);
    let error = keep_forever(&bench.sd, &listed).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(!bench.on_disk(&format!("{old}/backup.ini")).exists());
}

#[test]
fn a_mark_that_cannot_be_written_leaves_the_notes_as_they_were() {
    let bench = bench("mark-fails");
    let made = make(&bench, 1);
    let before = notes(&bench, &made[0]);
    let faulty = bench.faulty();
    faulty.fail(Op::Create, "backup.ini.part");
    assert!(keep_forever(&faulty, &made[0]).is_err());
    assert_eq!(notes(&bench, &made[0]), before);
    assert_eq!(bench.folder_names().len(), 1);
    assert_eq!(std::fs::read_dir(bench.on_disk(&made[0].path)).unwrap().count(), 2);
}

#[test]
fn deleting_a_version_removes_it_and_can_be_undone() {
    let bench = bench("delete-undo");
    let made = make(&bench, 2);
    delete_backup(&bench.sd, &bench.state, &bench.game, &made[0]).unwrap();
    assert_eq!(seqs(&bench), [2]);
    assert_eq!(bench.ended().last(), Some(&(Kind::Delete, JobEnd::Done)));
    let entries = crate::undo::entries(&bench.sd, &bench.state).unwrap();
    assert_eq!(entries.len(), 1);
    crate::undo::restore(&bench.sd, &bench.state, entries[0].id).unwrap();
    assert_eq!(seqs(&bench), [2, 1]);
    assert_eq!(files(&bench.on_disk(&format!("{}/save", made[0].path))), first_save());
}

#[test]
fn a_path_that_is_no_version_of_the_game_is_refused_and_nothing_goes() {
    let bench = bench("delete-other");
    let made = make(&bench, 1);
    let other = Backup { path: dirs::SAVES.to_string(), ..made[0].clone() };
    let error = delete_backup(&bench.sd, &bench.state, &bench.game, &other).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(bench.on_disk(dirs::SAVES).is_dir());
    assert_eq!(seqs(&bench), [1]);
    assert!(bench.ended().iter().all(|(kind, _)| *kind != Kind::Delete));
}

#[test]
fn a_delete_that_fails_is_told_and_touches_no_other_version() {
    let bench = bench("delete-fails");
    let made = make(&bench, 2);
    let faulty = bench.faulty();
    faulty.fail(Op::Rename, &format!("/{}", made[0].name()));
    faulty.fail(Op::RemoveDir, &format!("/{}", made[0].name()));
    assert!(delete_backup(&faulty, &bench.state, &bench.game, &made[0]).is_err());
    assert_eq!(seqs(&bench), [2]);
    assert_eq!(files(&bench.on_disk(&format!("{}/save", made[1].path))), first_save());
    assert!(matches!(bench.ended().last(), Some((Kind::Delete, JobEnd::Failed(_)))));
    let line = format!("DELETE {}: ", made[0].name());
    assert!(bench.logged().iter().any(|logged| logged.starts_with(&line)), "{:?}", bench.logged());
}

#[test]
fn a_version_the_undo_space_cannot_keep_is_still_deleted_as_asked() {
    let bench = bench("delete-unkept");
    let made = make(&bench, 2);
    let faulty = bench.faulty();
    faulty.fail(Op::Rename, &format!("/{}", made[0].name()));
    delete_backup(&faulty, &bench.state, &bench.game, &made[0]).unwrap();
    assert_eq!(seqs(&bench), [2]);
    assert!(!bench.on_disk(&made[0].path).exists());
    assert!(bench.logged().iter().any(|line| line.starts_with("KEEP ")), "{:?}", bench.logged());
    assert!(crate::undo::entries(&bench.sd, &bench.state).unwrap().is_empty());
}
