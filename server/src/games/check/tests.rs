use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::hex;
use crate::config::Settings;
use crate::failure::{Failure as Row, Fault};
use crate::games::tests::{card, fixture, on_card};
use crate::homebrew::fetch::FetchError;
use crate::host::HostFs;
use crate::http::framing::cut_short;
use crate::signature::signature_path;
use crate::signature::tests::{stand_in_key, stand_in_signature};
use crate::state::{Active, Kind, Reach, State};
use crate::storage::GAMES_INDEX_FILE;

mod full;
mod import;

const WHOLE: [&str; 3] = ["games.sha256", "games.sha256.sig", "games.tsv"];

fn hash_file(table: &[u8]) -> Vec<u8> {
    format!("{}\n", hex(&Sha256::digest(table)).to_ascii_lowercase()).into_bytes()
}

/// A job of the check's steps.
fn job() -> Active {
    let state: Arc<State> = State::new(Settings::default());
    state.begin(Kind::Check.into(), STEPS, Reach::Anywhere)
}

/// How the table is answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Body,
    /// Half the body, then the connection closes.
    Cut,
    /// The job is cancelled as the table arrives.
    CancelledIn,
    /// The job is cancelled once the table has come.
    CancelledAfter,
}

/// The table's repository: its files, and what was asked.
struct Site {
    hash: Vec<u8>,
    /// Over the hash; none publishes no signature.
    signature: Option<Vec<u8>>,
    /// None publishes no table.
    table: Option<Vec<u8>>,
    answer: Answer,
    asked: Vec<String>,
}

/// A body whose connection closed early.
struct Closing;

impl Read for Closing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(cut_short())
    }
}

impl Site {
    fn publishing(table: &str) -> Site {
        Site::holding(table.as_bytes().to_vec())
    }

    fn holding(table: Vec<u8>) -> Site {
        let hash = hash_file(&table);
        let signature = Some(stand_in_signature(&hash));
        Site { hash, signature, table: Some(table), answer: Answer::Body, asked: Vec::new() }
    }

    fn get(&mut self, address: &str, take: &mut Take<'_>, job: &Transfer) -> Result<Vec<u8>, Failure> {
        let name = address.strip_prefix(GAMES_BASE).and_then(|rest| rest.strip_prefix('/')).unwrap();
        self.asked.push(name.to_string());
        let missing = || Failure::from(FetchError::Status(404, None));
        if name == signature_path(TABLE.hash_name) {
            return take(&mut self.signature.as_deref().ok_or_else(missing)?);
        }
        if name == TABLE.hash_name {
            return take(&mut self.hash.as_slice());
        }
        assert_eq!(name, TABLE.name);
        let table = self.table.as_deref().ok_or_else(missing)?;
        match self.answer {
            Answer::Body => take(&mut &*table),
            Answer::Cut => take(&mut table[..table.len() / 2].chain(Closing)),
            Answer::CancelledIn => {
                job.cancel();
                take(&mut table[..table.len() / 2].chain(Closing))
            }
            Answer::CancelledAfter => {
                let took = take(&mut &*table);
                job.cancel();
                took
            }
        }
    }

    /// A check at `now`, and the steps its job counted.
    fn check_at(&mut self, fs: &dyn Fs, now: u64) -> (Result<Outcome, Failure>, u64) {
        let active = job();
        let mut get = |address: &str, take: &mut Take<'_>| self.get(address, take, &active.transfer);
        let found = check(fs, now, &stand_in_key(), &Floor::new(), &mut get, &active.transfer, &mut |_| {
            panic!("nothing waits")
        });
        (found, active.transfer.done())
    }

    fn check(&mut self, fs: &dyn Fs) -> Result<Outcome, Failure> {
        self.check_at(fs, 50).0
    }
}

/// The kept table, its hash, signature, index and check time.
fn kept(root: &Path) -> [Option<Vec<u8>>; 5] {
    [GAMES_FILE, GAMES_HASH_FILE, GAMES_HASH_SIGNATURE_FILE, GAMES_INDEX_FILE, TABLE.checked]
        .map(|path| std::fs::read(on_card(root, path)).ok())
}

/// Whether an unfinished table or index is left.
fn has_part(root: &Path) -> bool {
    [GAMES_FILE, GAMES_INDEX_FILE].iter().any(|path| on_card(root, &crate::card::part_path(path)).exists())
}

/// Another table: the fixture with one more row.
fn grown() -> String {
    fixture::table() + "0004000000F00000\tgame\t\t\t\t\t\t\t\tPlinth Arcade\tOwlfeather\tCTR-P-AQZE\n"
}

#[test]
fn a_new_table_is_streamed_kept_and_indexed() {
    let (fs, root) = card("check-new");
    assert_eq!(KeptGames::read(&fs), KeptGames::default());
    let mut site = Site::publishing(&fixture::table());
    assert_eq!(site.check_at(&fs, 50), (Ok(Outcome::Updated(fixture::ROWS)), 2));
    assert_eq!(site.asked, WHOLE);
    let [table, hash, signature, index, checked] = kept(&root);
    assert_eq!(table.unwrap(), fixture::table().into_bytes());
    assert_eq!((hash.unwrap(), signature, checked.unwrap()), (site.hash, site.signature, b"50\n".to_vec()));
    assert!(index.is_some() && !has_part(&root));
    let Ok(Found::Ready(catalogue)) = find(&fs) else { panic!("not indexed") };
    assert_eq!(catalogue.sha256().to_vec(), Sha256::digest(fixture::table()).to_vec());
    assert_eq!(KeptGames::read(&fs), KeptGames { checked: 50, games: fixture::ROWS, needs_index: false });
}

#[test]
fn the_same_hash_is_one_request_and_only_moves_the_time() {
    let (fs, root) = card("check-same");
    let mut site = Site::publishing(&fixture::table());
    site.check(&fs).unwrap();
    let [before @ .., _] = kept(&root);
    let written = std::fs::metadata(on_card(&root, GAMES_FILE)).unwrap().modified().unwrap();
    site.asked.clear();
    assert_eq!(site.check_at(&fs, 90).0, Ok(Outcome::Unchanged(fixture::ROWS)));
    assert_eq!(site.asked, WHOLE[..1]);
    let [after @ .., checked] = kept(&root);
    assert_eq!((after, checked.unwrap()), (before, b"90\n".to_vec()));
    assert_eq!(std::fs::metadata(on_card(&root, GAMES_FILE)).unwrap().modified().unwrap(), written);
}

#[test]
fn an_index_that_is_gone_is_made_again_without_a_download() {
    let (fs, root) = card("check-reindex");
    let mut site = Site::publishing(&fixture::table());
    site.check(&fs).unwrap();
    std::fs::remove_file(on_card(&root, GAMES_INDEX_FILE)).unwrap();
    assert_eq!(KeptGames::read(&fs), KeptGames { checked: 50, games: 0, needs_index: true });
    assert_eq!(reindex(&fs, &job().transfer), Ok(fixture::ROWS));
    assert!(matches!(find(&fs), Ok(Found::Ready(_))));
    std::fs::write(on_card(&root, GAMES_INDEX_FILE), b"KGG0 another layout").unwrap();
    assert!(KeptGames::read(&fs).needs_index);
    site.asked.clear();
    assert_eq!(site.check(&fs), Ok(Outcome::Unchanged(fixture::ROWS)));
    assert_eq!(site.asked, WHOLE[..1]);
    assert!(!KeptGames::read(&fs).needs_index);
    let cancelled = job();
    cancelled.transfer.cancel();
    let index = kept(&root)[3].clone();
    assert_eq!(reindex(&fs, &cancelled.transfer), Err(Failure::Unreachable(Fault::cancelled())));
    assert_eq!(kept(&root)[3], index);
}

#[test]
fn a_kept_table_that_changed_is_fetched_again() {
    let (fs, root) = card("check-damaged");
    let mut site = Site::publishing(&fixture::table());
    let changes: [&dyn Fn(); 4] = [
        &|| std::fs::remove_file(on_card(&root, GAMES_FILE)).unwrap(),
        &|| std::fs::write(on_card(&root, GAMES_FILE), grown()).unwrap(),
        &|| std::fs::write(on_card(&root, GAMES_HASH_FILE), hash_file(b"another")).unwrap(),
        &|| std::fs::write(on_card(&root, GAMES_HASH_SIGNATURE_FILE), [0; 64]).unwrap(),
    ];
    site.check(&fs).unwrap();
    for change in changes {
        change();
        site.asked.clear();
        assert_eq!(site.check(&fs), Ok(Outcome::Updated(fixture::ROWS)));
        assert_eq!(site.asked, WHOLE);
        assert_eq!(kept(&root)[0], site.table);
    }
}

#[test]
fn a_save_cut_between_its_renames_keeps_the_table() {
    let (fs, root) = card("check-cut");
    let mut site = Site::publishing(&fixture::table());
    site.check(&fs).unwrap();
    for file in [GAMES_FILE, GAMES_HASH_FILE, GAMES_HASH_SIGNATURE_FILE, TABLE.checked] {
        std::fs::rename(on_card(&root, file), on_card(&root, &crate::card::aside_path(file))).unwrap();
    }
    assert_eq!(KeptGames::read(&fs), KeptGames { checked: 50, games: fixture::ROWS, needs_index: false });
    site.asked.clear();
    assert_eq!((site.check(&fs), site.asked.len()), (Ok(Outcome::Unchanged(fixture::ROWS)), 1));
}

#[test]
fn a_table_signed_before_the_kept_one_is_refused() {
    let (fs, root) = card("check-older");
    let timed = |table: &str, seconds: u64| {
        let hash = [hash_file(table.as_bytes()), format!("signed\t{seconds}\n").into_bytes()].concat();
        Site { signature: Some(stand_in_signature(&hash)), hash, ..Site::publishing(table) }
    };
    timed(&grown(), 1_795_700_000).check(&fs).unwrap();
    let before = kept(&root);
    for mut replay in [timed(&fixture::table(), 1_795_600_000), Site::publishing(&fixture::table())] {
        assert_eq!(replay.check(&fs), Err(Failure::Older));
        assert_eq!((replay.asked.as_slice(), kept(&root)), (&WHOLE.map(String::from)[..2], before.clone()));
    }
    assert_eq!(timed(&fixture::table(), 1_795_800_000).check(&fs), Ok(Outcome::Updated(fixture::ROWS)));
}

/// Each bad answer, with its own cause.
fn bad_answers() -> Vec<(Site, Failure)> {
    let site = || Site::publishing(&grown());
    let mut wrong_hash = site();
    wrong_hash.table.as_mut().unwrap()[100] ^= 1;
    let mut tampered = site();
    tampered.signature.as_mut().unwrap()[3] ^= 1;
    let huge = [grown().as_bytes(), &vec![b'x'; TABLE_MAX_BYTES as usize]].concat();
    let cancelled = || Failure::Unreachable(Fault::cancelled());
    vec![
        (wrong_hash, Failure::Unreadable(Row::HashMismatch.into())),
        (Site { signature: None, ..site() }, Failure::Unsigned),
        (tampered, Failure::BadSignature),
        (Site { answer: Answer::Cut, ..site() }, Failure::Unreachable(Fault::of_io(&cut_short()))),
        (Site { answer: Answer::CancelledIn, ..site() }, Failure::Unreachable(Fault::of_io(&cut_short()))),
        (Site { answer: Answer::CancelledAfter, ..site() }, cancelled()),
        (Site { table: None, ..site() }, Failure::Answered(404, None)),
        (Site::holding(huge), Failure::Unreadable(Row::ReplyTooLarge.into())),
        (Site::publishing("title\tname\nno columns here\n"), Published::Table.unreadable()),
        (Site::publishing(&format!("{}\n", fixture::HEADER)), Published::Table.unreadable()),
    ]
}

#[test]
fn each_bad_answer_keeps_the_old_table_and_says_why() {
    let (fs, root) = card("check-bad");
    Site::publishing(&fixture::table()).check(&fs).unwrap();
    let before = kept(&root);
    for (mut site, why) in bad_answers() {
        assert_eq!(site.check_at(&fs, 70).0, Err(why.clone()));
        assert_eq!(kept(&root), before, "{why:?}");
        assert!(!has_part(&root), "{why:?}");
        assert!(matches!(find(&fs), Ok(Found::Ready(_))), "{why:?}");
    }
    assert_eq!(Site::publishing(&grown()).check(&fs), Ok(Outcome::Updated(fixture::ROWS + 1)));
}

#[test]
fn a_bad_answer_leaves_an_empty_card_without_a_table() {
    let (fs, root) = card("check-bad-first");
    for (mut site, why) in bad_answers() {
        assert_eq!(site.check(&fs), Err(why.clone()));
        assert_eq!((kept(&root), has_part(&root)), ([const { None }; 5], false), "{why:?}");
    }
}

#[test]
fn every_ending_has_its_own_line() {
    let words = |note: Note| note.text(lang::Language::DEFAULT.locale());
    assert_eq!(words(note(Outcome::Updated(7637))), "Check game library 7,637 games, table updated");
    assert_eq!(words(note(Outcome::Unchanged(1))), "Check game library 1 game, no change");
    assert_eq!(words(note(Outcome::Imported(3))), "Check game library 3 games, table from card");
    assert_eq!(words(failure_note(&Failure::NoWifi)), "Check game library: no Wi-Fi");
}
