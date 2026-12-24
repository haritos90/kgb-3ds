//! Halves of stopped backups are cleaned, and only those.

use super::bench::{bench, files, first_save};
use super::faulty::Op;
use crate::files::tripwire::{self, Act, Moment, Snag};
use crate::host::HostFs;
use crate::saves::{backups, folder};

#[test]
fn a_copy_that_fails_leaves_no_half_and_no_version() {
    let bench = bench("parts-copy");
    let faulty = bench.faulty();
    faulty.fail(Op::Create, "slot/2.sav");
    assert!(bench.back_up_on(&faulty, &crate::saves::Options::manual()).is_err());
    assert!(bench.folder_names().is_empty());
    assert!(backups(&bench.sd, &bench.game).is_empty());
}

#[test]
fn no_backup_begins_while_the_room_is_unknown() {
    let bench = bench("parts-room");
    let faulty = bench.faulty();
    faulty.fail(Op::Space, "");
    let kept = bench.back_up_on(&faulty, &crate::saves::Options::manual()).map(|_| ());
    let files = [("public.sav", 4)];
    let dsiware =
        crate::saves::back_up_dsiware(&bench.sd, &faulty, &bench.state, &bench.game, "/data", &files, None).map(|_| ());
    for refused in [kept, dsiware] {
        assert_eq!(refused.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    }
    assert!(!bench.on_disk(&folder(&bench.game)).exists());
}

#[test]
fn a_card_that_refuses_renames_keeps_no_backup_and_no_half() {
    let bench = bench("parts-rename");
    let faulty = bench.faulty();
    faulty.fail(Op::Rename, "");
    assert!(bench.back_up_on(&faulty, &crate::saves::Options::manual()).is_err());
    assert!(bench.folder_names().is_empty());
}

#[test]
fn a_half_that_cannot_be_removed_is_cleaned_at_the_next_backup() {
    let bench = bench("parts-stuck");
    let faulty = bench.faulty();
    faulty.fail(Op::Create, "slot/2.sav");
    faulty.fail(Op::RemoveDir, "");
    assert!(bench.back_up_on(&faulty, &crate::saves::Options::manual()).is_err());
    let left = bench.folder_names();
    assert_eq!(left.len(), 1);
    assert!(left[0].starts_with('.'), "{left:?}");
    assert!(backups(&bench.sd, &bench.game).is_empty());
    let made = bench.back_up().unwrap();
    assert_eq!(bench.folder_names(), [made.name().to_string()]);
}

#[test]
fn cleaning_halves_leaves_versions_old_and_new_alone() {
    let bench = bench("parts-beside");
    let made = bench.back_up().unwrap();
    let old = bench.on_disk(&format!("{}/20200101-000000/main.sav", folder(&bench.game)));
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, b"old").unwrap();
    std::fs::create_dir_all(bench.on_disk(&format!("{}/.20200102-000000/save", folder(&bench.game)))).unwrap();
    std::fs::create_dir_all(bench.on_disk(&format!("{}/.not-a-half", folder(&bench.game)))).unwrap();
    let next = bench.back_up().unwrap();
    assert_eq!(files(&bench.on_disk(&format!("{}/save", made.path))), first_save());
    assert_eq!(std::fs::read(old).unwrap(), b"old");
    let left = bench.folder_names();
    let has = |name: &str| left.iter().any(|each| each == name);
    assert!(has(".not-a-half") && !has(".20200102-000000"), "{left:?}");
    assert!(has(next.name()));
}

#[test]
fn a_half_that_cannot_be_cleaned_does_not_stop_the_next_backup() {
    let bench = bench("parts-blocked");
    std::fs::create_dir_all(bench.on_disk(&format!("{}/.20200102-000000", folder(&bench.game)))).unwrap();
    let faulty = bench.faulty();
    faulty.fail(Op::RemoveDir, "");
    let made = bench.back_up_on(&faulty, &crate::saves::Options::manual()).unwrap().into_backup();
    assert!(bench.folder_names().iter().any(|name| name == ".20200102-000000"));
    assert_eq!(backups(&bench.sd, &bench.game), [made]);
}

#[test]
fn a_name_that_does_not_read_is_no_free_one_for_a_backup() {
    let bench = bench("parts-unread");
    let unread: Moment = Box::new(|op| matches!(op, tripwire::Op::Stat(_)).then_some(Act::Fail));
    let sd = Snag { inner: HostFs::new(bench.on_disk("/")).unwrap(), state: bench.state.clone(), at: unread };
    let named = crate::saves::free_name(&sd, &folder(&bench.game), 0);
    assert_eq!(named.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
}
