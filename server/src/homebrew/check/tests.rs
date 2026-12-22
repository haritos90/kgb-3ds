use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::hex;
use crate::failure::Failure as Row;
use crate::homebrew::news::Mark;
use crate::homebrew::signed::MAX_HASH_BYTES;
use crate::homebrew::tests::{app, published};
use crate::homebrew::update::Take;
use crate::homebrew::{MAX_TABLE_BYTES, Release};
use crate::host::HostFs;
use crate::message::{Message, Value};
use crate::signature::tests::{stand_in_key, stand_in_signature};
use crate::signature::{RELEASE_KEY, SIGNATURE_BYTES, TABLE_KEY, signature_path};
use crate::state::Note;

mod import;
mod signed_time;

fn card(name: &str) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/homebrew-check-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    (root.clone(), HostFs::new(&root).unwrap())
}

/// A file in the app's folder.
fn kept(root: &Path, name: &str) -> Vec<u8> {
    std::fs::read(root.join("3ds/kgb").join(name)).unwrap()
}

fn paddle() -> Release {
    Release { ids: vec![0xF_A001], ..app("Paddle", "v3.2.1", "2026-05-01") }
}

fn newer() -> Release {
    Release { version: "v3.3.0".into(), ..paddle() }
}

/// Signs a published hash.
type Signer = fn(&[u8]) -> Vec<u8>;

/// The stand-in's signature with one bit changed.
fn flipped(hash: &[u8]) -> Vec<u8> {
    let mut signature = stand_in_signature(hash);
    signature[5] ^= 1;
    signature
}

/// The hash file of `table`, as published.
fn hash_of(table: &[u8]) -> Vec<u8> {
    format!("{}\n", hex(&Sha256::digest(table)).to_ascii_lowercase()).into_bytes()
}

/// The failure a warned line names.
fn cause(note: &Note) -> Row {
    let cause = |value: &Value| if let Value::Cause(fault) = value { Some(fault.failure) } else { None };
    note.values().iter().find_map(cause).unwrap()
}

/// What the table's repository publishes, and what was asked.
struct Site {
    hash: Vec<u8>,
    /// Signs the published hash; none publishes no signature.
    sign: Option<Signer>,
    /// The key the check trusts.
    key: Key,
    table: Vec<u8>,
    asked: Vec<String>,
    /// What its accepted signed times lift.
    floor: Floor,
    /// Causes of the lines a check logged besides its result.
    warned: Vec<Row>,
}

impl Site {
    fn publishing(rows: &[Release]) -> Site {
        Site::holding(published(rows).into_bytes())
    }

    /// A site publishing `table`, whatever it holds.
    fn holding(table: Vec<u8>) -> Site {
        let (sign, key) = (Some(stand_in_signature as Signer), stand_in_key());
        let hash = hash_of(&table);
        Site { hash, sign, key, table, asked: Vec::new(), floor: Floor::new(), warned: Vec::new() }
    }

    fn get(&mut self, url: &str, take: &mut Take<'_>) -> Result<Vec<u8>, Failure> {
        let name = url.strip_prefix(DATA_BASE).and_then(|rest| rest.strip_prefix('/')).unwrap();
        self.asked.push(name.to_string());
        match name {
            HASH_NAME => take(&mut self.hash.as_slice()),
            TABLE_NAME => take(&mut self.table.as_slice()),
            _ => {
                assert_eq!(name, signature_path(HASH_NAME));
                let signature = self.sign.map(|sign| sign(&self.hash)).ok_or(FetchError::Status(404, None))?;
                take(&mut signature.as_slice())
            }
        }
    }

    fn check(&mut self, fs: &HostFs, now: u64) -> Result<Outcome, Failure> {
        let (key, floor, mut warned) = (self.key, std::mem::take(&mut self.floor), Vec::new());
        let get = &mut |url: &str, take: &mut Take<'_>| self.get(url, take);
        let result = check(fs, now, &key, &floor, get, &mut |note| warned.push(cause(&note)));
        (self.floor, self.warned) = (floor, [std::mem::take(&mut self.warned), warned].concat());
        result
    }
}

const WHOLE: [&str; 3] = ["homebrew.sha256", "homebrew.sha256.sig", "homebrew.tsv"];

/// A check without network, and what it warned of.
fn offline(fs: &dyn Fs, now: u64, key: &Key) -> (Result<Outcome, Failure>, Vec<Row>) {
    let mut warned = Vec::new();
    let no_network = &mut |_: &str, _: &mut Take<'_>| Err(FetchError::NoNetwork.into());
    let result = check(fs, now, key, &Floor::new(), no_network, &mut |note| warned.push(cause(&note)));
    (result, warned)
}

#[test]
fn a_new_table_is_kept_with_the_check_time() {
    let (root, fs) = card("new");
    assert_eq!(last_checked(&fs), 0);
    let mut site = Site::publishing(&[paddle()]);
    assert_eq!(site.check(&fs, 1_795_700_000), Ok(Outcome::Updated(1)));
    assert_eq!((Releases::kept(&fs).releases, last_checked(&fs)), (vec![paddle()], 1_795_700_000));
    assert_eq!(kept(&root, "homebrew.checked"), b"1795700000\n");
    assert_eq!((kept(&root, "homebrew.tsv"), kept(&root, "homebrew.sha256")), (site.table, site.hash));
    assert_eq!(site.asked, WHOLE);
    assert!(!root.join("3ds/kgb/homebrew.tsv.part").exists());
}

#[test]
fn the_same_hash_asks_once_and_only_moves_the_time() {
    let (root, fs) = card("same");
    let mut site = Site::publishing(&[paddle(), app("Relay", "v1", "")]);
    site.check(&fs, 10).unwrap();
    site.asked.clear();
    assert_eq!(site.check(&fs, 20), Ok(Outcome::Unchanged(2)));
    assert_eq!((site.asked.as_slice(), last_checked(&fs)), (&["homebrew.sha256".to_string()][..], 20));
    std::fs::remove_file(root.join("3ds/kgb/homebrew.checked")).unwrap();
    assert_eq!(last_checked(&fs), 0);
    assert_eq!(site.check(&fs, 25), Ok(Outcome::Unchanged(2)));
    assert_eq!(last_checked(&fs), 25);
}

#[test]
fn a_changed_table_replaces_the_kept_one_and_leaves_marks() {
    let (_, fs) = card("changed");
    let marks = |now| {
        let news = News::read(&fs, now);
        (news.mark("Paddle"), news.mark("Relay"))
    };
    Site::publishing(&[paddle()]).check(&fs, 10).unwrap();
    assert_eq!(marks(10), (None, None));
    let mut site = Site::publishing(&[newer(), app("Relay", "v1", "")]);
    assert_eq!(site.check(&fs, 40), Ok(Outcome::Updated(2)));
    assert_eq!(site.asked, WHOLE);
    assert_eq!(Releases::kept(&fs).releases[0], newer());
    assert_eq!(marks(40), (Some(Mark::Updated), Some(Mark::New)));
    assert_eq!(site.check(&fs, 50), Ok(Outcome::Unchanged(2)));
    assert_eq!(marks(50), (Some(Mark::Updated), Some(Mark::New)));
}

#[test]
fn a_kept_table_that_changed_is_fetched_again() {
    let (root, fs) = card("damaged");
    let mut site = Site::publishing(&[paddle()]);
    let at = |name: &str| root.join("3ds/kgb").join(name);
    let changes: [&dyn Fn(); 5] = [
        &|| std::fs::remove_file(at("homebrew.tsv")).unwrap(),
        &|| std::fs::write(at("homebrew.tsv"), published(&[newer()])).unwrap(),
        &|| std::fs::write(at("homebrew.sha256"), hash_of(b"another")).unwrap(),
        &|| std::fs::remove_file(at("homebrew.sha256.sig")).unwrap(),
        &|| std::fs::write(at("homebrew.sha256.sig"), flipped(&kept(&root, "homebrew.sha256"))).unwrap(),
    ];
    site.check(&fs, 10).unwrap();
    for change in changes {
        change();
        site.asked.clear();
        assert_eq!(site.check(&fs, 20), Ok(Outcome::Updated(1)));
        assert_eq!(
            (site.asked.as_slice(), Releases::kept(&fs).releases),
            (&WHOLE.map(String::from)[..], vec![paddle()])
        );
    }
}

#[test]
fn a_save_cut_between_its_renames_keeps_the_table_and_its_marks() {
    let (root, fs) = card("cut");
    Site::publishing(&[paddle()]).check(&fs, 10).unwrap();
    let mut site = Site::publishing(&[newer()]);
    site.check(&fs, 20).unwrap();
    let cut = || {
        for file in [RELEASES_FILE, HASH_FILE, HASH_SIGNATURE_FILE, NEWS_FILE, TABLE.checked] {
            let at = |path: &str| root.join(path.trim_start_matches('/'));
            std::fs::rename(at(file), at(&card::aside_path(file))).unwrap();
        }
    };
    let held = || (Releases::kept(&fs).releases, News::read(&fs, 20).mark("Paddle"));
    let whole = (vec![newer()], Some(Mark::Updated));
    // A check without an answer, then the next start.
    cut();
    assert_eq!(offline(&fs, 30, &stand_in_key()).0, Err(Failure::NoWifi));
    assert_eq!(held(), whole);
    cut();
    assert_eq!((last_checked(&fs), held()), (20, whole));
    site.asked.clear();
    assert_eq!((site.check(&fs, 40), site.asked.len()), (Ok(Outcome::Unchanged(1)), 1));
}

#[test]
fn a_table_of_the_former_layout_counts_as_none() {
    let (root, fs) = card("former");
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    let former = b"checked\t5\nname\tversion\treleased\tids\tfiles\ttitle\tabout\thow\tplaces\tmarker\tgames\tsaves\n";
    let hash = hash_of(former);
    let files = [("homebrew.tsv", &former[..]), ("homebrew.sha256", &hash[..]), ("homebrew.checked", b"5\t1\n")];
    files.iter().for_each(|(name, bytes)| std::fs::write(root.join("3ds/kgb").join(name), bytes).unwrap());
    assert_eq!((last_checked(&fs), Releases::kept(&fs)), (0, Releases::default()));
    assert_eq!(Site::publishing(&[paddle()]).check(&fs, 20), Ok(Outcome::Updated(1)));
    assert_eq!((last_checked(&fs), News::read(&fs, 20)), (20, News::default()));
    // Its check file holds a count after the time.
    std::fs::write(root.join("3ds/kgb/homebrew.checked"), "30\t1\n").unwrap();
    assert_eq!(last_checked(&fs), 30);
}

#[test]
fn a_bad_download_keeps_the_last_good_table() {
    let (root, fs) = card("bad");
    Site::publishing(&[paddle()]).check(&fs, 10).unwrap();
    let fresh = || Site::publishing(&[newer()]);
    let mismatch = || Failure::Unreadable(Row::HashMismatch.into());
    let too_large = || Failure::Unreadable(Row::ReplyTooLarge.into());
    let cut = |site: Site| Site { table: site.table[..site.table.len() - 1].to_vec(), ..site };
    let other_hash = Site { hash: hash_of(b"another"), ..fresh() };
    let endings = [
        (cut(fresh()), mismatch(), 3),
        (other_hash, mismatch(), 3),
        (Site { hash: b"not a hash\n".to_vec(), ..fresh() }, Published::Hash.unreadable(), 1),
        (Site { hash: vec![b'0'; MAX_HASH_BYTES + 1], ..fresh() }, too_large(), 1),
        (Site::holding(vec![b'x'; MAX_TABLE_BYTES + 1]), too_large(), 3),
        (Site::holding(b"no header here\n".to_vec()), Published::Table.unreadable(), 3),
        (Site::publishing(&[]), Published::Table.unreadable(), 3),
        (Site { sign: None, ..fresh() }, Failure::Unsigned, 2),
        (Site { sign: Some(flipped), ..fresh() }, Failure::BadSignature, 2),
        (Site { sign: Some(|_| stand_in_signature(b"another hash\n")), ..fresh() }, Failure::BadSignature, 2),
        (Site { sign: Some(|hash| [stand_in_signature(hash), vec![0]].concat()), ..fresh() }, Failure::BadSignature, 2),
        (Site { key: TABLE_KEY, ..fresh() }, Failure::BadSignature, 2),
        (Site { key: RELEASE_KEY, ..fresh() }, Failure::BadSignature, 2),
    ];
    for (mut site, failure, asked) in endings {
        assert_eq!((site.check(&fs, 20), site.asked.len()), (Err(failure), asked));
        assert_eq!((Releases::kept(&fs).releases, last_checked(&fs)), (vec![paddle()], 10));
        assert!(
            !["homebrew-news.tsv.part", "homebrew.tsv.part"]
                .iter()
                .any(|part| root.join("3ds/kgb").join(part).exists())
        );
    }
    assert_eq!(fresh().check(&fs, 30), Ok(Outcome::Updated(1)));
}

#[test]
fn an_answer_that_fails_keeps_its_cause_and_the_kept_table() {
    let (_, fs) = card("unanswered");
    Site::publishing(&[paddle()]).check(&fs, 10).unwrap();
    let mut site = Site::publishing(&[newer()]);
    let host = || Some("raw.githubusercontent.com".to_string());
    let lost = || Failure::Unreachable(Row::RequestTimeout.into());
    let endings = [
        (HASH_NAME, FetchError::Status(404, host()), Failure::Answered(404, host())),
        (HASH_NAME, FetchError::NoNetwork, Failure::NoWifi),
        (TABLE_NAME, FetchError::Status(404, host()), Failure::Answered(404, host())),
        (TABLE_NAME, FetchError::TimedOut, lost()),
        ("homebrew.sha256.sig", FetchError::Status(404, host()), Failure::Unsigned),
        ("homebrew.sha256.sig", FetchError::TimedOut, lost()),
    ];
    for (name, error, failure) in endings {
        let get = &mut |url: &str, take: &mut Take<'_>| {
            if url.ends_with(&format!("/{name}")) { Err(error.clone().into()) } else { site.get(url, take) }
        };
        assert_eq!(check(&fs, 20, &stand_in_key(), &Floor::new(), get, &mut |_| {}), Err(failure), "{name}");
        assert_eq!((Releases::kept(&fs).releases, last_checked(&fs)), (vec![paddle()], 10));
    }
}

#[test]
fn an_unwritable_card_keeps_the_last_good_table() {
    let (root, fs) = card("unwritable");
    let mut site = Site::publishing(&[paddle()]);
    site.check(&fs, 10).unwrap();
    std::fs::create_dir(root.join("3ds/kgb/homebrew.checked.part")).unwrap();
    assert!(matches!(site.check(&fs, 20), Err(Failure::NotSaved(_))));
    assert_eq!((Releases::kept(&fs).releases, last_checked(&fs)), (vec![paddle()], 10));
}

/// Fails at once with its error.
struct Failing(Option<io::Error>);

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        self.0.take().map_or(Ok(0), Err)
    }
}

#[test]
fn transport_errors_keep_their_cause() {
    let wrapped = |error: FetchError| read_at_most(Failing(Some(io::Error::other(error))), 9).unwrap_err();
    assert_eq!(wrapped(FetchError::Refused), Failure::Refused);
    assert_eq!(wrapped(FetchError::NoNetwork), Failure::NoWifi);
    assert_eq!(wrapped(FetchError::TimedOut), Failure::Unreachable(Row::RequestTimeout.into()));
    let reset = || io::Error::new(io::ErrorKind::ConnectionReset, "reset");
    let plain = read_at_most(Failing(Some(reset())), 9);
    assert_eq!(plain, Err(Failure::Unreachable(Fault::of_io(&reset()))));
    assert_eq!(read_at_most([0; 10].as_slice(), 9), Err(Failure::Unreadable(Row::ReplyTooLarge.into())));
    let host = || Some("raw.githubusercontent.com".to_string());
    assert_eq!(Failure::from(FetchError::Status(503, host())), Failure::Answered(503, host()));
    assert_eq!(Failure::from(FetchError::Status(404, None)), Failure::Answered(404, None));
}

#[test]
fn every_ending_has_its_own_line() {
    let failures = [
        Failure::NoWifi,
        Failure::Unreachable(Row::RequestTimeout.into()),
        Failure::Answered(503, None),
        Failure::Refused,
        Failure::Unsigned,
        Failure::BadSignature,
        Published::Hash.unreadable(),
        Failure::NotSaved(Row::SdFull.into()),
        Failure::Older,
    ];
    let rows = [
        Row::NoWifi,
        Row::RequestTimeout,
        Row::SiteAnswered,
        Row::SecureFailed,
        Row::PublishedUnsigned,
        Row::PublishedSignatureWrong,
        Row::PublishedUnreadable,
        Row::SdFull,
        Row::ListOlder,
    ];
    assert!(failures.iter().map(|failure| failure.fault().failure).eq(rows));
    let full = failure_note(&Failure::NotSaved(Row::SdFull.into()));
    assert_eq!(full.words(lang::Language::DEFAULT.locale()), [Row::SdFull.message(lang::Language::DEFAULT)]);
    assert!(failures.iter().all(|failure| failure_note(failure).message == Message::HomebrewCheckFailed));
    assert!(failures.iter().map(|failure| cause(&failure_note(failure))).eq(rows));
    let endings = [Outcome::Updated(3), Outcome::Unchanged(3), Outcome::Imported(3)];
    let mut messages: Vec<Message> = endings.iter().map(|outcome| note(*outcome).message).collect();
    messages.push(Message::HomebrewCheckFailed);
    let keys: std::collections::HashSet<&str> = messages.iter().map(|message| message.key()).collect();
    assert_eq!(keys.len(), messages.len());
    assert_eq!(note(Outcome::Updated(3)).words(lang::Language::DEFAULT.locale()), ["3"]);
}
