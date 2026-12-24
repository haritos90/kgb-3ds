//! An automatic copy equal to the newest is not kept.

use super::bench::{Bench, bench, first_save};
use super::faulty::Op;
use crate::saves::{Backup, Hash, Made, Options, Origin, backups};
use crate::state::{JobEnd, Kind};
use crate::storage::saves::tests::GAME;

fn auto(fingerprint: Option<&str>) -> Options<'static> {
    Options {
        origin: Origin::Auto,
        fingerprint: fingerprint.and_then(|word| Hash::parse(&word_hash(word))),
        ..Options::manual()
    }
}

fn word_hash(word: &str) -> String {
    format!("sha256:{}", word.repeat(64))
}

fn notes(bench: &Bench, version: &Backup) -> String {
    std::fs::read_to_string(bench.on_disk(&format!("{}/backup.ini", version.path))).unwrap()
}

#[test]
fn an_automatic_copy_of_a_changed_save_is_kept() {
    let bench = bench("discard-changed");
    let first = bench.back_up().unwrap();
    bench.play();
    let Made::New(second) = bench.back_up_as(&auto(Some("a"))).unwrap() else { panic!("not kept") };
    let info = second.info.unwrap();
    assert_eq!((info.seq, info.origin, info.fingerprint), (2, Origin::Auto, Hash::parse(&word_hash("a"))));
    assert_eq!(backups(&bench.sd, &bench.game).len(), 2);
    assert_ne!(first.path, second.path);
}

#[test]
fn an_automatic_copy_equal_to_the_newest_is_dropped_and_its_fingerprint_noted() {
    let bench = bench("discard-same");
    let first = bench.back_up().unwrap();
    let before = bench.folder_names();
    let made = bench.back_up_as(&auto(Some("b"))).unwrap();
    let Made::Same(newest) = made else { panic!("kept") };
    assert_eq!(newest.path, first.path);
    assert_eq!(bench.folder_names(), before);
    assert_eq!(backups(&bench.sd, &bench.game).len(), 1);
    let info = crate::saves::Info::parse(&notes(&bench, &first)).unwrap();
    assert_eq!(info.fingerprint, Hash::parse(&word_hash("b")));
    assert_eq!((info.seq, info.content, info.origin), (1, first.info.unwrap().content, Origin::Manual));
    assert_eq!(bench.ended().last(), Some(&(Kind::Backup, JobEnd::Done)));
}

#[test]
fn a_dropped_copy_replaces_an_older_fingerprint_and_keeps_the_other_notes() {
    let bench = bench("discard-replace");
    bench.back_up_as(&auto(Some("a"))).unwrap();
    let newest = bench.back_up_as(&auto(Some("b"))).unwrap().into_backup();
    let text = notes(&bench, &newest);
    assert_eq!(text.matches("fingerprint=").count(), 1, "{text}");
    assert!(text.contains(&word_hash("b")) && !text.contains(&word_hash("a")), "{text}");
    assert!(text.contains("origin=auto") && text.contains("seq=1"), "{text}");
}

#[test]
fn a_dropped_copy_without_a_fingerprint_leaves_the_notes_as_they_were() {
    let bench = bench("discard-plain");
    let first = bench.back_up().unwrap();
    let text = notes(&bench, &first);
    assert!(matches!(bench.back_up_as(&auto(None)).unwrap(), Made::Same(_)));
    assert_eq!(notes(&bench, &first), text);
}

#[test]
fn a_copy_asked_for_by_hand_is_kept_even_when_equal() {
    let bench = bench("discard-manual");
    bench.back_up().unwrap();
    assert!(matches!(bench.back_up_as(&Options::manual()).unwrap(), Made::New(_)));
    assert_eq!(backups(&bench.sd, &bench.game).len(), 2);
}

#[test]
fn only_the_newest_version_is_compared() {
    let bench = bench("discard-older");
    bench.back_up().unwrap();
    bench.play();
    bench.back_up().unwrap();
    std::fs::remove_dir_all(bench.shelf.save(GAME)).unwrap();
    bench.shelf.fill(GAME, &[("main.sav", b"first"), ("slot/2.sav", b"second")]);
    assert_eq!(bench.save(), first_save());
    assert!(matches!(bench.back_up_as(&auto(Some("c"))).unwrap(), Made::New(_)));
    assert_eq!(backups(&bench.sd, &bench.game).len(), 3);
}

#[test]
fn an_old_newest_version_has_nothing_to_compare_with() {
    let bench = bench("discard-old");
    let old = format!("{}/20200101-000000", crate::saves::folder(&bench.game));
    std::fs::create_dir_all(bench.on_disk(&format!("{old}/slot"))).unwrap();
    std::fs::write(bench.on_disk(&format!("{old}/main.sav")), b"first").unwrap();
    std::fs::write(bench.on_disk(&format!("{old}/slot/2.sav")), b"second").unwrap();
    assert!(matches!(bench.back_up_as(&auto(Some("a"))).unwrap(), Made::New(_)));
    assert_eq!(backups(&bench.sd, &bench.game).len(), 2);
}

#[test]
fn a_failed_note_leaves_the_newest_version_and_no_half_copy() {
    let bench = bench("discard-fails");
    let first = bench.back_up().unwrap();
    let text = notes(&bench, &first);
    let before = bench.folder_names();
    let faulty = bench.faulty();
    faulty.fail(Op::Create, "backup.ini.kgb-part");
    let error = bench.back_up_on(&faulty, &auto(Some("a"))).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(notes(&bench, &first), text);
    assert_eq!(bench.folder_names(), before);
    assert!(matches!(bench.ended().last(), Some((Kind::Backup, JobEnd::Failed(_)))));
}
