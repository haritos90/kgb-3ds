use std::path::{Path, PathBuf};

use super::*;
use crate::failure::Failure as Row;
use crate::homebrew::Release;
use crate::homebrew::unpack::tests::gzip;
use crate::host::HostFs;
use crate::message::{Message, Value};
use crate::signature::tests::{stand_in_key, stand_in_signature};
use crate::signature::{RELEASE_KEY, SIGNATURE_BYTES, signature_path};
use crate::state::Note;

mod floor;
mod import;

fn card(name: &str) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/homebrew-check-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    (root.clone(), HostFs::new(&root).unwrap())
}

fn on_card(root: &Path) -> Releases {
    Releases::parse(&std::fs::read_to_string(root.join("3ds/kgb/homebrew.tsv")).unwrap())
}

fn ftpd() -> Release {
    Release {
        name: "ftpd".into(),
        version: "v3.2.1".into(),
        released: "2026-05-01".into(),
        ids: vec![0xB_EEF5],
        files: vec!["ftpd.3dsx".into()],
        ..Release::default()
    }
}

/// Signs a published hash.
type Signer = fn(&[u8]) -> Vec<u8>;

/// The stand-in's signature with one bit changed.
fn flipped(hash: &[u8]) -> Vec<u8> {
    let mut signature = stand_in_signature(hash);
    signature[5] ^= 1;
    signature
}

/// Where the branch publishes the hash's signature.
fn signature_url() -> String {
    signature_path(&format!("{DATA_BASE}/{HASH_NAME}"))
}

/// A data branch: table, hash, and what was asked.
struct Branch {
    hash: Vec<u8>,
    /// Signs the published hash; none publishes no signature.
    sign: Option<Signer>,
    /// The key the check trusts.
    key: Key,
    table: Vec<u8>,
    asked: Vec<String>,
    /// Patches by the old hash they start from.
    patches: Vec<(String, Vec<u8>)>,
    /// Causes of the lines a check logged besides its result.
    warned: Vec<Row>,
    /// The floor its checks raise.
    floor: Floor,
}

impl Branch {
    fn publishing(list: &Releases) -> Branch {
        let plain = list.serialize().into_bytes();
        let hash = format!("{}  homebrew.tsv\n", hex(&Sha256::digest(&plain)).to_ascii_lowercase()).into_bytes();
        let (sign, key) = (Some(stand_in_signature as Signer), stand_in_key());
        let (asked, patches, warned, floor) = (Vec::new(), Vec::new(), Vec::new(), Floor::new());
        Branch { hash, sign, key, table: gzip(&plain), asked, patches, warned, floor }
    }

    fn fetch(&mut self, url: &str, most: usize) -> Result<Vec<u8>, Failure> {
        self.asked.push(url.rsplit('/').next().unwrap_or_default().to_string());
        if url.contains("/patches/") {
            let name = url.rsplit('/').next().unwrap_or_default();
            let found = self.patches.iter().find(|(from, _)| format!("{from}.txt.gz") == name);
            return found.map_or(Err(FetchError::Status(404, None).into()), |(_, text)| {
                read_at_most(gzip(text).as_slice(), most)
            });
        }
        if url == signature_url() {
            let signature = self.sign.map(|sign| sign(&self.hash)).ok_or(FetchError::Status(404, None))?;
            return read_at_most(signature.as_slice(), most);
        }
        let body = if url.ends_with(HASH_NAME) { &self.hash } else { &self.table };
        read_at_most(body.as_slice(), most)
    }

    fn check(&mut self, fs: &HostFs, now: u64) -> Result<Outcome, Failure> {
        let (key, floor, mut warned) = (self.key, std::mem::take(&mut self.floor), Vec::new());
        let fetch = &mut |url: &str, most| self.fetch(url, most);
        let result = check(fs, now, &key, &floor, fetch, &mut |note| warned.push(cause(&note)));
        self.warned.extend(warned);
        self.floor = floor;
        result
    }
}

#[test]
fn a_new_table_is_kept_with_the_check_time() {
    let (root, fs) = card("new");
    assert_eq!(last_checked(&fs), 0);
    let published = Releases { checked: 1_795_000_000, releases: vec![ftpd()] };
    let mut branch = Branch::publishing(&published);
    assert_eq!(branch.check(&fs, 1_795_700_000), Ok(Outcome::Updated(1)));
    assert_eq!(on_card(&root), published);
    assert_eq!(last_checked(&fs), 1_795_700_000);
    assert_eq!(std::fs::read_to_string(root.join("3ds/kgb/homebrew.checked")).unwrap(), "1795700000\t1\n");
    assert_eq!(branch.asked, ["homebrew.sha256", "homebrew.sha256.sig", "homebrew.tsv.gz"]);
    assert!(!root.join("3ds/kgb/homebrew.tsv.part").exists());
}

#[test]
fn the_same_hash_only_moves_the_time() {
    let (root, fs) = card("same");
    let mut branch = Branch::publishing(&Releases { checked: 5, releases: vec![ftpd()] });
    branch.check(&fs, 10).unwrap();
    branch.asked.clear();
    // A changed table on the card proves no rewrite.
    let marked = Releases { checked: 99, releases: vec![ftpd()] };
    std::fs::write(root.join("3ds/kgb/homebrew.tsv"), marked.serialize()).unwrap();
    assert_eq!(branch.check(&fs, 20), Ok(Outcome::Unchanged(1)));
    assert_eq!(branch.asked, ["homebrew.sha256", "homebrew.sha256.sig"]);
    assert_eq!((on_card(&root), last_checked(&fs)), (marked, 20));
    std::fs::remove_file(root.join("3ds/kgb/homebrew.checked")).unwrap();
    assert_eq!(last_checked(&fs), 99);
    assert_eq!(branch.check(&fs, 25), Ok(Outcome::Unchanged(1)));
    assert_eq!(last_checked(&fs), 25);
    let newer = Release { version: "v3.3.0".into(), ..ftpd() };
    let mut branch = Branch::publishing(&Releases { checked: 30, releases: vec![newer.clone()] });
    assert_eq!(branch.check(&fs, 40), Ok(Outcome::Updated(1)));
    assert_eq!(on_card(&root).releases, [newer]);
}

#[test]
fn a_lost_table_is_fetched_again() {
    let (root, fs) = card("lost");
    let mut branch = Branch::publishing(&Releases { checked: 5, releases: vec![ftpd()] });
    branch.check(&fs, 10).unwrap();
    std::fs::remove_file(root.join("3ds/kgb/homebrew.tsv")).unwrap();
    assert_eq!(branch.check(&fs, 20), Ok(Outcome::Updated(1)));
}

#[test]
fn bad_downloads_keep_the_last_good_table() {
    let (root, fs) = card("bad");
    let good = Releases { checked: 5, releases: vec![ftpd()] };
    Branch::publishing(&good).check(&fs, 10).unwrap();
    let before = on_card(&root);
    let mut damaged = Branch::publishing(&Releases { checked: 6, releases: Vec::new() });
    damaged.table = gzip(b"checked\t6\n");
    assert_eq!(damaged.check(&fs, 20), Err(Failure::Unreadable(Row::HashMismatch.into())));
    let mut junk = Branch::publishing(&good);
    junk.hash = b"not a hash\n".to_vec();
    assert_eq!(junk.check(&fs, 20), Err(Published::Hash.unreadable()));
    let bomb = vec![b'x'; MAX_TABLE_BYTES + 1];
    let hash = format!("{}\n", hex(&Sha256::digest(&bomb))).into_bytes();
    let mut huge = Branch { hash, table: gzip(&bomb), ..Branch::publishing(&good) };
    let unpacked =
        |detail: &str| Failure::Unreadable(Fault { failure: Row::TableUnpackFailed, detail: Some(detail.into()) });
    assert_eq!(huge.check(&fs, 20), Err(unpacked("TooLarge")));
    let fresh = Releases { checked: 7, releases: vec![Release { version: "v9".into(), ..ftpd() }] };
    let mut plain = Branch::publishing(&fresh);
    plain.table = fresh.serialize().into_bytes();
    assert_eq!(plain.check(&fs, 20), Err(unpacked("NotGzip")));
    let mut flipped = Branch::publishing(&fresh);
    flipped.table[14] ^= 0xff;
    assert!(matches!(flipped.check(&fs, 20), Err(Failure::Unreadable(_))));
    let text = b"no header here\n".to_vec();
    let hash = format!("{}\n", hex(&Sha256::digest(&text))).into_bytes();
    let mut odd = Branch { hash, table: gzip(&text), ..Branch::publishing(&good) };
    assert_eq!(odd.check(&fs, 20), Err(Published::Table.unreadable()));
    assert_eq!(on_card(&root), before);
}

#[test]
fn an_unwritable_card_keeps_the_last_good_table() {
    let (root, fs) = card("unwritable");
    let mut branch = Branch::publishing(&Releases { checked: 5, releases: vec![ftpd()] });
    branch.check(&fs, 10).unwrap();
    std::fs::create_dir(root.join("3ds/kgb/homebrew.checked.part")).unwrap();
    assert!(matches!(branch.check(&fs, 20), Err(Failure::NotSaved(_))));
    assert_eq!((on_card(&root).checked, last_checked(&fs)), (5, 10));
}

fn hash_of(list: &Releases) -> String {
    hex(&Sha256::digest(list.serialize().as_bytes())).to_ascii_lowercase()
}

/// A patch in the tool's format.
fn patch_between(old: &Releases, new: &Releases) -> Vec<u8> {
    let rows = |list: &Releases| list.serialize().lines().skip(2).map(String::from).collect::<Vec<_>>();
    let (before, after) = (rows(old), rows(new));
    let gone = before.iter().filter(|row| !after.contains(row)).map(|row| format!("-{row}\n"));
    let came = after.iter().filter(|row| !before.contains(row)).map(|row| format!("+{row}\n"));
    let head = format!("from {}\nto {}\nchecked\t{}\n", hash_of(old), hash_of(new), new.checked);
    head.into_bytes().into_iter().chain(gone.chain(came).flat_map(String::into_bytes)).collect()
}

/// A card with the old table; a branch publishing new.
fn patched_branch(name: &str) -> (PathBuf, HostFs, Releases, Branch) {
    let (root, fs) = card(name);
    let old = Releases { checked: 5, releases: vec![ftpd()] };
    Branch::publishing(&old).check(&fs, 10).unwrap();
    let newer = Release { version: "v3.3.0".into(), ..ftpd() };
    let new = Releases { checked: 30, releases: vec![newer, Release { name: "new".into(), ..ftpd() }] };
    let mut branch = Branch::publishing(&new);
    branch.patches.push((hash_of(&old), patch_between(&old, &new)));
    (root, fs, new, branch)
}

#[test]
fn a_patch_gives_the_new_table_without_the_whole_one() {
    let (root, fs, new, mut branch) = patched_branch("patch");
    let kept_hash = hash_of(&Releases { checked: 5, releases: vec![ftpd()] });
    assert_eq!(branch.check(&fs, 40), Ok(Outcome::Updated(2)));
    let asked = ["homebrew.sha256".to_string(), "homebrew.sha256.sig".into(), format!("{kept_hash}.txt.gz")];
    assert_eq!(branch.asked, asked);
    assert_eq!((on_card(&root), last_checked(&fs)), (new.clone(), 40));
    let hash = std::fs::read(root.join("3ds/kgb/homebrew.sha256")).unwrap();
    assert_eq!(hash_in(&hash), Ok(hash_of(&new)));
    branch.asked.clear();
    assert_eq!(branch.check(&fs, 50), Ok(Outcome::Unchanged(2)));
}

#[test]
fn without_a_usable_patch_the_whole_table_comes() {
    let (root, fs, new, mut branch) = patched_branch("fallback");
    branch.patches[0].1.extend_from_slice(b"+extra\tv\t\t\t\n");
    assert_eq!(branch.check(&fs, 40), Ok(Outcome::Updated(2)));
    assert_eq!(branch.asked.last().map(String::as_str), Some("homebrew.tsv.gz"));
    assert_eq!(on_card(&root).releases, new.releases);
    let (_, fs, _, mut missing) = patched_branch("missing");
    missing.patches.clear();
    assert_eq!(missing.check(&fs, 40), Ok(Outcome::Updated(2)));
    assert_eq!(missing.asked.len(), 4);
}

#[test]
fn a_bad_patch_and_a_bad_table_keep_the_old_one() {
    let (root, fs, _, mut branch) = patched_branch("both-bad");
    branch.patches[0].1.extend_from_slice(b"+extra\tv\t\t\t\n");
    branch.table = gzip(b"checked\t6\n");
    assert_eq!(branch.check(&fs, 40), Err(Failure::Unreadable(Row::HashMismatch.into())));
    assert_eq!(on_card(&root).releases, [ftpd()]);
}

#[test]
fn no_kept_table_means_no_patch() {
    let (root, fs, new, mut branch) = patched_branch("no-kept");
    std::fs::remove_file(root.join("3ds/kgb/homebrew.tsv")).unwrap();
    assert_eq!(branch.check(&fs, 40), Ok(Outcome::Updated(2)));
    assert_eq!(branch.asked, ["homebrew.sha256", "homebrew.sha256.sig", "homebrew.tsv.gz"]);
    assert_eq!(on_card(&root).releases, new.releases);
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
    let (_, fs) = card("refused");
    let refuse = &mut |_: &str, _| Err(FetchError::Refused.into());
    let refused = check(&fs, 1, &stand_in_key(), &Floor::new(), refuse, &mut |_| {});
    assert_eq!(refused, Err(Failure::Refused));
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
    let note = Failure::NotSaved(Row::SdFull.into()).note();
    assert_eq!(note.words(lang::Language::DEFAULT.locale()), [Row::SdFull.message(lang::Language::DEFAULT)]);
    assert!(failures.iter().all(|failure| failure.note().message == Message::HomebrewCheckFailed));
    assert!(failures.iter().map(|failure| cause(&failure.note())).eq(rows));
    let endings = [Outcome::Updated(3), Outcome::Unchanged(3), Outcome::Imported(3)];
    let mut messages: Vec<Message> = endings.iter().map(|outcome| outcome.note().message).collect();
    messages.push(Message::HomebrewCheckFailed);
    let keys: std::collections::HashSet<&str> = messages.iter().map(|message| message.key()).collect();
    assert_eq!(keys.len(), messages.len());
    assert_eq!(Outcome::Updated(3).note().words(lang::Language::DEFAULT.locale()), ["3"]);
}

/// Places a table, its hash and the stand-in's signature.
fn place(root: &Path, hash: &[u8], table: &[u8]) {
    let folder = root.join("3ds/kgb/import");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("homebrew.sha256"), hash).unwrap();
    std::fs::write(folder.join("homebrew.sha256.sig"), stand_in_signature(hash)).unwrap();
    std::fs::write(folder.join("homebrew.tsv.gz"), table).unwrap();
}

fn waiting(root: &Path) -> bool {
    let names = ["homebrew.tsv.gz", "homebrew.sha256", "homebrew.sha256.sig"];
    names.iter().any(|name| root.join("3ds/kgb/import").join(name).exists())
}

fn no_network(_: &str, _: usize) -> Result<Vec<u8>, Failure> {
    Err(FetchError::NoNetwork.into())
}

/// The failure a warned line names.
fn cause(note: &Note) -> Row {
    let cause = |value: &Value| if let Value::Cause(fault) = value { Some(fault.failure) } else { None };
    note.values().iter().find_map(cause).unwrap()
}

/// A check without network, and what it warned of.
fn offline(fs: &HostFs, now: u64, key: &Key) -> (Result<Outcome, Failure>, Vec<Row>) {
    offline_raising(fs, now, key, &Floor::new())
}

/// The same, raising `floor`.
fn offline_raising(fs: &HostFs, now: u64, key: &Key, floor: &Floor) -> (Result<Outcome, Failure>, Vec<Row>) {
    let mut warned = Vec::new();
    let result = check(fs, now, key, floor, &mut no_network, &mut |note| warned.push(cause(&note)));
    (result, warned)
}

#[test]
fn a_download_needs_the_keys_signature() {
    let (root, fs) = card("unsigned");
    let good = Releases { checked: 5, releases: vec![ftpd()] };
    Branch::publishing(&good).check(&fs, 10).unwrap();
    let fresh = Releases { checked: 7, releases: vec![Release { version: "v9".into(), ..ftpd() }] };
    let mut unsigned = Branch { sign: None, ..Branch::publishing(&fresh) };
    assert_eq!(unsigned.check(&fs, 20), Err(Failure::Unsigned));
    assert_eq!(unsigned.asked, ["homebrew.sha256", "homebrew.sha256.sig"]);
    let mut tampered = Branch { sign: Some(flipped), ..Branch::publishing(&fresh) };
    assert_eq!(tampered.check(&fs, 20), Err(Failure::BadSignature));
    let mut replaced = Branch { sign: Some(|_| stand_in_signature(b"another hash\n")), ..Branch::publishing(&fresh) };
    assert_eq!(replaced.check(&fs, 20), Err(Failure::BadSignature));
    let mut long =
        Branch { sign: Some(|hash| [stand_in_signature(hash), vec![0]].concat()), ..Branch::publishing(&fresh) };
    assert_eq!(long.check(&fs, 20), Err(Failure::BadSignature));
    let mut other = Branch { key: RELEASE_KEY, ..Branch::publishing(&fresh) };
    assert_eq!(other.check(&fs, 20), Err(Failure::BadSignature));
    let mut lost = Branch::publishing(&fresh);
    let mut asked = 0;
    let result = check(
        &fs,
        20,
        &stand_in_key(),
        &Floor::new(),
        &mut |url, most| {
            asked += 1;
            if url == signature_url() { Err(FetchError::TimedOut.into()) } else { lost.fetch(url, most) }
        },
        &mut |_| {},
    );
    assert_eq!((result, asked), (Err(Failure::Unreachable(Row::RequestTimeout.into())), 2));
    assert_eq!((on_card(&root), last_checked(&fs)), (good, 10));
    assert_eq!(Branch::publishing(&fresh).check(&fs, 30), Ok(Outcome::Updated(1)));
}
