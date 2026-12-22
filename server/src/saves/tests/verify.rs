//! A backup is checked before it overwrites a save.

use std::io;
use std::path::Path;

use super::bench::{Bench, bench, first_save, played_save};
use super::faulty::Op;
use crate::failure::Failure;
use crate::platform::Fs;
use crate::saves::hash::tree_hash;
use crate::saves::layout::save_path;
use crate::saves::{Backup, backups};
use crate::state::{JobEnd, Kind};
use crate::storage::saves::tests::{GAME, OTHER};

fn refused(result: io::Result<Backup>) -> Option<Failure> {
    Failure::carried(&result.unwrap_err())
}

/// A backup, then the save played on, then `damage` done.
fn damaged(name: &str, damage: impl FnOnce(&Path)) -> (Bench, Backup) {
    let bench = bench(name);
    let made = bench.back_up().unwrap();
    bench.play();
    damage(&bench.on_disk(&made.path));
    (bench, made)
}

/// The restore refused, and nothing was written or kept.
fn assert_refused(bench: &Bench, made: &Backup) {
    assert_eq!(refused(bench.restore(made)), Some(Failure::BackupDamaged));
    assert_eq!(bench.save(), played_save());
    assert_eq!(bench.commits(), 0);
    assert_eq!(backups(&bench.sd, &bench.game).len(), 1);
    assert!(matches!(bench.ended().last(), Some((Kind::Restore, JobEnd::Failed(_)))));
    assert!(bench.logged().iter().any(|line| line.starts_with("RESTORE Skyglider: Resort")), "{:?}", bench.logged());
}

fn notes(at: &Path) -> String {
    std::fs::read_to_string(at.join("backup.ini")).unwrap()
}

#[test]
fn the_stored_hash_is_what_reading_the_backup_back_gives() {
    let bench = bench("verify-readback");
    std::fs::create_dir_all(bench.shelf.save(GAME).join("empty/inner")).unwrap();
    let made = bench.back_up().unwrap();
    let read = tree_hash(&bench.sd, &save_path(&made.path), None).unwrap();
    assert_eq!(read, made.info.unwrap().content);
}

#[test]
fn a_changed_byte_is_refused() {
    let (bench, made) = damaged("verify-byte", |at| std::fs::write(at.join("save/main.sav"), b"firsT").unwrap());
    assert_refused(&bench, &made);
}

#[test]
fn a_missing_file_is_refused() {
    let (bench, made) = damaged("verify-missing", |at| std::fs::remove_file(at.join("save/slot/2.sav")).unwrap());
    assert_refused(&bench, &made);
}

#[test]
fn an_extra_file_is_refused() {
    let (bench, made) = damaged("verify-extra", |at| std::fs::write(at.join("save/more.sav"), b"x").unwrap());
    assert_refused(&bench, &made);
}

#[test]
fn a_lost_save_folder_is_refused() {
    let (bench, made) = damaged("verify-folder", |at| std::fs::remove_dir_all(at.join("save")).unwrap());
    assert_refused(&bench, &made);
}

#[test]
fn notes_naming_other_content_are_refused() {
    let (bench, made) = damaged("verify-content", |at| {
        let zeros = format!("sha256:{}", "0".repeat(64));
        let text = notes(at);
        let content = text.lines().find_map(|line| line.strip_prefix("content=")).unwrap();
        std::fs::write(at.join("backup.ini"), text.replace(content, &zeros)).unwrap();
    });
    assert_refused(&bench, &made);
}

#[test]
fn notes_of_another_game_are_refused() {
    let (bench, made) = damaged("verify-other", |at| {
        let other = format!("id={OTHER:016X}");
        std::fs::write(at.join("backup.ini"), notes(at).replace("id=0004000000126300", &other)).unwrap();
    });
    assert_refused(&bench, &made);
}

#[test]
fn unreadable_notes_are_refused_not_taken_for_an_old_backup() {
    let (bench, made) =
        damaged("verify-garbage", |at| std::fs::write(at.join("backup.ini"), b"\xff\xfe nonsense").unwrap());
    assert_refused(&bench, &made);
}

#[test]
fn a_whole_backup_restores_after_the_check() {
    let bench = bench("verify-whole");
    let made = bench.back_up().unwrap();
    bench.play();
    bench.restore(&made).unwrap();
    assert_eq!(bench.save(), first_save());
    assert!(bench.sd.stat(&made.path).is_ok());
}

#[test]
fn an_old_backup_without_notes_restores_as_before() {
    let bench = bench("verify-old");
    let old = format!("{}/20200101-000000", crate::saves::folder(&bench.game));
    std::fs::create_dir_all(bench.on_disk(&format!("{old}/slot"))).unwrap();
    std::fs::write(bench.on_disk(&format!("{old}/main.sav")), b"old").unwrap();
    std::fs::write(bench.on_disk(&format!("{old}/slot/2.sav")), b"older").unwrap();
    bench.play();
    let listed = backups(&bench.sd, &bench.game);
    assert_eq!(listed.len(), 1);
    bench.restore(&listed[0]).unwrap();
    assert_eq!(
        bench.save(),
        [("main.sav".to_string(), b"old".to_vec()), ("slot/2.sav".to_string(), b"older".to_vec())]
    );
}

#[test]
fn a_restore_stopped_during_the_check_changes_nothing() {
    let bench = bench("verify-cancel");
    let made = bench.back_up().unwrap();
    bench.play();
    let (faulty, state) = (bench.faulty(), bench.state.clone());
    faulty.on(Op::Open, "save/main.sav", move || {
        state.cancel_all();
    });
    assert!(bench.restore_on(&faulty, &made).is_err());
    assert_eq!(bench.save(), played_save());
    assert_eq!(bench.commits(), 0);
    assert_eq!(backups(&bench.sd, &bench.game).len(), 1);
    assert!(matches!(bench.ended().last(), Some((Kind::Restore, JobEnd::Cancelled))));
}

#[test]
fn a_file_that_cannot_be_read_is_not_called_damaged() {
    let bench = bench("verify-unreadable");
    let made = bench.back_up().unwrap();
    bench.play();
    let faulty = bench.faulty();
    faulty.fail(Op::Open, "save/main.sav");
    let error = bench.restore_on(&faulty, &made).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(bench.save(), played_save());
    assert_eq!(backups(&bench.sd, &bench.game).len(), 1);
}

#[test]
fn a_card_that_cannot_keep_the_save_is_not_an_unreadable_save() {
    let bench = bench("verify-card");
    let made = bench.back_up().unwrap();
    bench.play();
    let faulty = bench.faulty();
    faulty.fail(Op::Create, "new.sav");
    let error = bench.restore_on(&faulty, &made).unwrap_err();
    assert_eq!(Failure::of_io(&error), Failure::AccessDenied);
    assert_eq!((bench.save(), bench.commits()), (played_save(), 0));
}
