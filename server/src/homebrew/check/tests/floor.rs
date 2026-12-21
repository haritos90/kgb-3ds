//! The trusted time, moved only by signed times.

use super::*;
use crate::net::anchors::floor::{self, FLOOR};
use crate::storage::HASH_SIGNATURE_FILE;

/// Where `file` lies under the card's `root`.
fn on_card_at(root: &Path, file: &str) -> PathBuf {
    root.join(file.trim_start_matches('/'))
}

/// A console clock set back to 2011.
const CLOCK_2011: u64 = 1_300_000_000;
const DAY: u64 = 86_400;

/// A later time, past the app's own date.
fn ahead() -> u64 {
    floor::built() + 400 * DAY
}

/// A branch whose hash file carries its signing time.
fn timed(list: &Releases, signed: u64) -> Branch {
    let hash = format!("{}\nsigned\t{signed}\n", hash_of(list)).into_bytes();
    Branch { hash, ..Branch::publishing(list) }
}

/// The floor after a restart, read from the card.
fn restarted(fs: &HostFs) -> u64 {
    let floor = Floor::new();
    floor.lift(kept_time(fs, &stand_in_key()).unwrap_or(0));
    floor.now()
}

#[test]
fn a_signed_time_line_moves_the_floor_and_outlives_a_restart() {
    let (root, fs) = card("floor-line");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    let mut branch = timed(&list, ahead());
    assert_eq!(branch.check(&fs, CLOCK_2011), Ok(Outcome::Updated(1)));
    assert_eq!((branch.floor.now(), restarted(&fs)), (ahead(), ahead()));
    assert_eq!(std::fs::read(on_card_at(&root, HASH_FILE)).unwrap(), branch.hash);
    // The same table signed again: only the hash file moves.
    let mut later = timed(&list, ahead() + DAY);
    assert_eq!(later.check(&fs, CLOCK_2011), Ok(Outcome::Unchanged(1)));
    assert_eq!(later.asked, ["homebrew.sha256", "homebrew.sha256.sig"]);
    assert_eq!((later.floor.now(), restarted(&fs)), (ahead() + DAY, ahead() + DAY));
    let (root, fs) = card("floor-line-import");
    let imported = timed(&list, ahead() + 2 * DAY);
    place(&root, &imported.hash, &imported.table);
    let raised = Floor::new();
    assert_eq!(offline_raising(&fs, CLOCK_2011, &stand_in_key(), &raised).0, Ok(Outcome::Imported(1)));
    assert_eq!((raised.now(), restarted(&fs)), (ahead() + 2 * DAY, ahead() + 2 * DAY));
    assert_eq!(FLOOR.now(), floor::built(), "the process-wide floor stays");
}

#[test]
fn a_signed_tables_own_time_moves_the_floor_until_a_restart() {
    let (_, fs) = card("floor-future");
    let list = Releases { checked: ahead(), releases: vec![ftpd()] };
    let mut branch = Branch::publishing(&list);
    assert_eq!(branch.check(&fs, CLOCK_2011), Ok(Outcome::Updated(1)));
    assert_eq!((branch.floor.now(), restarted(&fs)), (ahead(), floor::built()));
    let (root, fs) = card("floor-future-import");
    let later = Releases { checked: ahead() + DAY, ..list };
    let branch = Branch::publishing(&later);
    place(&root, &branch.hash, &branch.table);
    let raised = Floor::new();
    assert_eq!(offline_raising(&fs, CLOCK_2011, &stand_in_key(), &raised).0, Ok(Outcome::Imported(1)));
    assert_eq!((raised.now(), restarted(&fs)), (ahead() + DAY, floor::built()));
    assert_eq!(FLOOR.now(), floor::built(), "the process-wide floor stays");
}

#[test]
fn a_forged_time_moves_nothing() {
    let (root, fs) = card("floor-forged");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    let mut unsigned = Branch { sign: None, ..timed(&list, ahead()) };
    assert_eq!(unsigned.check(&fs, ahead()), Err(Failure::Unsigned));
    let mut forged = Branch { sign: Some(flipped), ..timed(&list, ahead()) };
    assert_eq!(forged.check(&fs, ahead()), Err(Failure::BadSignature));
    assert_eq!(
        (unsigned.floor.now(), forged.floor.now(), restarted(&fs)),
        (floor::built(), floor::built(), floor::built())
    );
    // A later time written on the card breaks its signature.
    timed(&list, ahead()).check(&fs, 10).unwrap();
    let kept = std::fs::read_to_string(on_card_at(&root, HASH_FILE)).unwrap();
    let moved = kept.replace(&ahead().to_string(), &(ahead() + 400 * DAY).to_string());
    std::fs::write(on_card_at(&root, HASH_FILE), &moved).unwrap();
    assert_eq!(restarted(&fs), floor::built());
    // A file signed by another key moves nothing either.
    std::fs::write(on_card_at(&root, HASH_FILE), &kept).unwrap();
    assert_eq!((kept_time(&fs, &stand_in_key()), kept_time(&fs, &RELEASE_KEY)), (Some(ahead()), None));
    // A table changed on the card is not signed again.
    let edited = Releases { checked: ahead() + DAY, releases: vec![ftpd()] };
    std::fs::write(on_card_at(&root, RELEASES_FILE), edited.serialize()).unwrap();
    let mut again = timed(&list, ahead());
    assert_eq!(again.check(&fs, ahead()), Ok(Outcome::Unchanged(1)));
    assert_eq!(again.floor.now(), ahead());
}

#[test]
fn a_hash_file_without_the_line_moves_nothing_and_breaks_nothing() {
    let (root, fs) = card("floor-unlined");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    let mut today = Branch::publishing(&list);
    assert_eq!(today.check(&fs, 10), Ok(Outcome::Updated(1)));
    assert_eq!((today.floor.now(), restarted(&fs)), (floor::built(), floor::built()));
    assert_eq!(kept_time(&fs, &stand_in_key()), None);
    today.asked.clear();
    assert_eq!(today.check(&fs, 20), Ok(Outcome::Unchanged(1)));
    assert_eq!(today.asked, ["homebrew.sha256", "homebrew.sha256.sig"]);
    // This update's first start: a bare hash, no signature.
    std::fs::write(on_card_at(&root, HASH_FILE), format!("{}\n", hash_of(&list))).unwrap();
    std::fs::remove_file(on_card_at(&root, HASH_SIGNATURE_FILE)).unwrap();
    assert_eq!(restarted(&fs), floor::built());
    let mut lined = timed(&list, ahead());
    assert_eq!(lined.check(&fs, 30), Ok(Outcome::Unchanged(1)));
    assert_eq!(lined.asked, ["homebrew.sha256", "homebrew.sha256.sig"]);
    assert_eq!((on_card(&root), restarted(&fs)), (list, ahead()));
}

#[test]
fn both_forms_of_the_hash_file_give_the_same_hash() {
    let hash = hash_of(&Releases { checked: 5, releases: vec![ftpd()] });
    let lined = format!("{hash}\nsigned\t{}\n", ahead());
    assert_eq!(hash_in(format!("{hash}\n").as_bytes()), Ok(hash.clone()));
    assert_eq!(hash_in(lined.as_bytes()), Ok(hash.clone()));
    assert_eq!((signed_time(lined.as_bytes()), signed_time(format!("{hash}\n").as_bytes())), (Some(ahead()), None));
    let wrong = ["signed\t5\n{hash}\n", "{hash}\n\nsigned\t5\n", "{hash}\nsigned 5\n", "{hash}\nsigned\t-5\n"];
    for wrong in wrong.map(|form| form.replace("{hash}", &hash)) {
        assert_eq!(signed_time(wrong.as_bytes()), None, "{wrong}");
    }
}

#[test]
fn an_older_signed_file_never_replaces_the_kept_one() {
    let (root, fs) = card("floor-older");
    let list = Releases { checked: 5, releases: vec![ftpd()] };
    timed(&list, ahead() + DAY).check(&fs, 10).unwrap();
    let kept = || std::fs::read(on_card_at(&root, HASH_FILE)).unwrap();
    let before = kept();
    let newer = Releases { checked: 6, releases: vec![Release { version: "v3.3.0".into(), ..ftpd() }] };
    let mut older = timed(&newer, ahead());
    assert_eq!(older.check(&fs, 20), Err(Failure::Older));
    assert_eq!(older.asked, ["homebrew.sha256", "homebrew.sha256.sig"]);
    assert_eq!((on_card(&root), kept(), last_checked(&fs)), (list.clone(), before.clone(), 10));
    assert_eq!(timed(&list, ahead()).check(&fs, 30), Err(Failure::Older));
    assert_eq!((kept(), restarted(&fs)), (before.clone(), ahead() + DAY));
    // Without the table, an older file is refused, not taken.
    std::fs::remove_file(on_card_at(&root, RELEASES_FILE)).unwrap();
    assert_eq!(older.check(&fs, 40), Err(Failure::Older));
    assert_eq!(kept(), before);
}

#[test]
fn the_consoles_clock_never_moves_the_floor() {
    for (name, clock) in [("floor-clock-2011", CLOCK_2011), ("floor-clock-ahead", ahead())] {
        let (_, fs) = card(name);
        let list = Releases { checked: 5, releases: vec![ftpd()] };
        let mut branch = Branch::publishing(&list);
        assert_eq!(branch.check(&fs, clock), Ok(Outcome::Updated(1)));
        assert_eq!((branch.floor.now(), restarted(&fs), last_checked(&fs)), (floor::built(), floor::built(), clock));
    }
}
