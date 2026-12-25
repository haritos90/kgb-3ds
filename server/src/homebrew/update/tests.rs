use std::path::PathBuf;

use lang::Language;

use super::*;
use crate::bytes::hex;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem};
use crate::platform::Space;
use crate::signature::tests::{stand_in_key, stand_in_signature};

const RUNNING: &str = "0.32.5";
/// The kept package, under the host card's root.
const KEPT: &str = "3ds/kgb/update/kgb.cia";

/// A package whose header tells its whole size.
fn package(content: usize) -> Vec<u8> {
    let mut bytes = vec![0xAB; 0x2240 + content];
    bytes[..0x2040].fill(0);
    bytes[..4].copy_from_slice(&0x2020u32.to_le_bytes());
    bytes[0x10..0x14].copy_from_slice(&0x200u32.to_le_bytes());
    bytes[0x18..0x20].copy_from_slice(&(content as u64).to_le_bytes());
    bytes
}

/// Where the release `version` has its package.
fn package_url(version: &str) -> String {
    format!("https://github.com/haritos90/kgb-3ds/releases/download/v{version}/kgb.cia")
}

/// `version` signed for the package `bytes`.
fn newest(version: &str, bytes: &[u8]) -> Newest {
    let file = format!("{version}\t{}\n", hex(&Sha256::digest(bytes))).into_bytes();
    let signature = stand_in_signature(&file);
    Newest::of(Signed { file, signature }).unwrap()
}

/// An empty card for the test `name`, apart from others.
fn card(name: &str, space: Option<Space>) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/update-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = HostFs::new(&root).unwrap();
    (root, if let Some(space) = space { fs.with_space(space) } else { fs })
}

/// What `bring` returned, the downloads asked, the log.
struct Run {
    ready: Option<Ready>,
    asked: usize,
    state: Arc<State>,
}

impl Run {
    fn logged(&self) -> Vec<String> {
        self.state.with_log_since(0, |page| page.lines.map(|line| line.text(Language::DEFAULT.locale())).collect())
    }

    fn ended(&self) -> Option<JobEnd> {
        self.state.finished().into_iter().find_map(|finished| match finished {
            crate::state::Finished::Job(job) if job.job.kind == Kind::Download => Some(job.end),
            _ => None,
        })
    }
}

/// Brings `newest` while the site serves `served` for the package.
fn bring_served(fs: &HostFs, newest: &Newest, served: &[u8], cancels: bool) -> Run {
    let state = State::new(Settings::default());
    let mut asked = 0;
    let mut get = |job: &Transfer, url: &str, sink: &mut Take<'_>| {
        assert_eq!(url, package_url(&newest.latest.version));
        asked += 1;
        if cancels {
            state.transfers().iter().for_each(|transfer| transfer.cancel());
            assert!(job.is_cancelled(), "the getter is handed the row that was cancelled");
        }
        sink(&mut &served[..])
    };
    let ready =
        bring(&HostSystem::default(), &state, fs, &stand_in_key(), RUNNING, newest, &mut get).unwrap_or_default();
    Run { ready, asked, state }
}

#[test]
fn a_newer_release_is_downloaded_checked_and_kept() {
    let (root, fs) = card("newer", None);
    let bytes = package(4096);
    let run = bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false);
    let ready = run.ready.clone().unwrap();
    assert_eq!((ready.version.as_str(), run.asked), ("0.40.0", 1));
    assert_eq!(std::fs::read(root.join(KEPT)).unwrap(), bytes);
    assert_eq!(run.ended(), Some(JobEnd::Ready));
    assert!(run.logged().iter().any(|line| line.ends_with(&format!("GET {NAME} 0.40.0 12.6K, ready to install"))));
    assert_eq!(kept(&fs, &stand_in_key(), RUNNING), Some(ready.clone()));
    assert!(
        Release::vouched(&stand_in_key(), &ready.line, &ready.signature)
            .is_some_and(|release| release.is_package(&Sha256::digest(&bytes)))
    );
    // The next launch finds it whole and downloads nothing.
    let again = bring_served(&fs, &newest("0.40.0", &bytes), b"", false);
    assert_eq!((again.ready.clone(), again.asked, again.ended()), (Some(ready), 0, None));
}

#[test]
fn a_release_published_since_the_check_changes_nothing() {
    let (root, fs) = card("published-since", None);
    let (named, since) = (package(4096), package(8192));
    let newest = newest("0.40.0", &named);
    let (state, mut sent) = (State::new(Settings::default()), 0);
    let mut get = |_: &Transfer, url: &str, sink: &mut Take<'_>| {
        let body = if url == package_url("0.40.0") { &named } else { &since };
        sent += body.len();
        sink(&mut body.as_slice())
    };
    let ready = bring(&HostSystem::default(), &state, &fs, &stand_in_key(), RUNNING, &newest, &mut get).unwrap();
    assert_eq!(ready.map(|ready| ready.version).as_deref(), Some("0.40.0"));
    assert_eq!((std::fs::read(root.join(KEPT)).unwrap() == named, sent), (true, named.len()));
}

#[test]
fn a_release_withdrawn_since_the_check_says_what_the_site_answered() {
    let (root, fs) = card("withdrawn", None);
    let (named, since) = (package(64), package(128));
    let newest = newest("0.40.0", &named);
    let (state, mut asked) = (State::new(Settings::default()), Vec::new());
    let mut get = |_: &Transfer, url: &str, sink: &mut Take<'_>| {
        asked.push(url.to_string());
        if url == package_url("0.40.0") {
            return Err(Failure::Answered(404, Some("github.com".into())));
        }
        sink(&mut since.as_slice())
    };
    let fault = bring(&HostSystem::default(), &state, &fs, &stand_in_key(), RUNNING, &newest, &mut get).unwrap_err();
    assert_eq!((fault.failure, asked), (failure::Failure::SiteMissing, vec![package_url("0.40.0")]));
    let run = Run { ready: None, asked: 1, state };
    assert_eq!(run.ended(), Some(JobEnd::Failed(fault)));
    let line = format!("GET {NAME} 0.40.0: GitHub answered an error (404)");
    assert!(run.logged().iter().any(|logged| logged.ends_with(&line)), "{:?}", run.logged());
    assert!(!root.join("3ds/kgb/update").exists());
}

#[test]
fn an_equal_or_older_release_downloads_nothing_and_clears_the_card() {
    let (root, fs) = card("current", None);
    let bytes = package(64);
    bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false).ready.unwrap();
    for version in [RUNNING, "0.31.0"] {
        let run = bring_served(&fs, &newest(version, &bytes), &bytes, false);
        assert_eq!((run.ready.clone(), run.asked, run.ended()), (None, 0, None), "{version}");
        assert!(!root.join("3ds/kgb/update").exists(), "{version}");
    }
}

#[test]
fn a_package_other_than_the_signed_one_is_deleted() {
    let (root, fs) = card("mismatch", None);
    let (signed, served) = (package(64), package(128));
    let run = bring_served(&fs, &newest("0.40.0", &signed), &served, false);
    assert_eq!(run.ready, None);
    let fault = Fault::from(failure::Failure::ReleaseMismatch);
    assert_eq!(run.ended(), Some(JobEnd::Failed(fault)));
    let line = format!("GET {NAME} 0.40.0: package is not the signed release");
    assert!(run.logged().iter().any(|logged| logged.ends_with(&line)), "{:?}", run.logged());
    assert!(!root.join("3ds/kgb/update").exists());
}

#[test]
fn a_bad_signature_downloads_nothing() {
    let (root, fs) = card("unsigned", None);
    let bytes = package(64);
    let mut forged = newest("0.40.0", &bytes);
    forged.proof.signature[3] ^= 1;
    let run = bring_served(&fs, &forged, &bytes, false);
    assert_eq!((run.ready.clone(), run.asked), (None, 0));
    assert_eq!(run.ended(), Some(JobEnd::Failed(Failure::BadSignature.fault())));
    assert!(!root.join("3ds/kgb/update").exists());
    // Nor is a forged file kept on the card trusted.
    bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false).ready.unwrap();
    std::fs::write(root.join("3ds/kgb/update/version.txt.sig"), &forged.proof.signature).unwrap();
    assert_eq!(tidy(&fs, &stand_in_key(), RUNNING), None);
    assert!(!root.join("3ds/kgb/update").exists());
}

#[test]
fn a_cancelled_download_keeps_nothing() {
    let (root, fs) = card("cancelled", None);
    let bytes = package(64);
    let run = bring_served(&fs, &newest("0.40.0", &bytes), &bytes, true);
    assert_eq!((run.ready.clone(), run.ended()), (None, Some(JobEnd::Cancelled)));
    assert!(run.logged().iter().any(|line| line.ends_with("cancelled, nothing kept")));
    assert!(!root.join("3ds/kgb/update").exists());
}

#[test]
fn a_card_without_room_takes_no_download() {
    let bytes = package(1 << 20);
    let (root, fs) = card("full", Some(Space { free: bytes.len() as u64, total: 1 << 30 }));
    let run = bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false);
    assert_eq!(run.ready, None);
    assert_eq!(run.ended(), Some(JobEnd::Failed(failure::Failure::SdFull.into())));
    let line = format!("GET {NAME} 0.40.0: insufficient SD space");
    assert!(run.logged().iter().any(|logged| logged.ends_with(&line)), "{:?}", run.logged());
    assert!(!root.join("3ds/kgb/update").exists());
}

#[test]
fn a_body_longer_or_shorter_than_its_header_is_refused() {
    let (root, fs) = card("sizes", None);
    let bytes = package(64);
    let longer = [bytes.as_slice(), b"more"].concat();
    let run = bring_served(&fs, &newest("0.40.0", &longer), &longer, false);
    assert_eq!(run.ended(), Some(JobEnd::Failed(failure::Failure::ReplyTooLarge.into())));
    let shorter = &bytes[..bytes.len() - 1];
    let run = bring_served(&fs, &newest("0.40.0", shorter), shorter, false);
    assert!(run.ready.is_none() && matches!(run.ended(), Some(JobEnd::Failed(_))));
    let run = bring_served(&fs, &newest("0.40.0", b"not a package"), b"not a package", false);
    assert!(run.ready.is_none() && matches!(run.ended(), Some(JobEnd::Failed(_))));
    assert!(!root.join("3ds/kgb/update").exists());
}

#[test]
fn a_discarded_release_leaves_other_files_in_its_folder() {
    let (root, fs) = card("discard-beside", None);
    let bytes = package(64);
    bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false).ready.unwrap();
    let beside = root.join("3ds/kgb/update/notes.txt");
    std::fs::write(&beside, "kept").unwrap();
    discard(&fs);
    assert!(!root.join(KEPT).exists());
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "kept");
    std::fs::remove_file(&beside).unwrap();
    discard(&fs);
    assert!(!root.join("3ds/kgb/update").exists());
}

#[test]
fn a_kept_release_lasts_only_while_newer_and_whole() {
    let (root, fs) = card("tidy", None);
    let bytes = package(64);
    let ready = bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false).ready;
    assert_eq!(tidy(&fs, &stand_in_key(), RUNNING), ready);
    // Installed: the package went, its line follows.
    std::fs::remove_file(root.join(KEPT)).unwrap();
    assert_eq!(tidy(&fs, &stand_in_key(), RUNNING), None);
    assert!(!root.join("3ds/kgb/update").exists());
    bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false).ready.unwrap();
    assert_eq!(tidy(&fs, &stand_in_key(), "0.40.0"), None);
    assert!(!root.join("3ds/kgb/update").exists());
    // A changed package is fetched again.
    bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false).ready.unwrap();
    std::fs::write(root.join(KEPT), package(128)).unwrap();
    let run = bring_served(&fs, &newest("0.40.0", &bytes), &bytes, false);
    assert_eq!((run.ready.is_some(), run.asked), (true, 1));
}
