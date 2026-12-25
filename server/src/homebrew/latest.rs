//! The app's own newest release, as GitHub publishes it.

use std::io;

use super::check::{self, Failure, Fetch, Published, Signed};
use super::fetch::repository;
use super::update::PACKAGE_NAME;
use crate::failure::Fault;
use crate::platform::Fs;
use crate::signature::Key;
use crate::state::{JobEnd, Note};
use crate::version::Version;
use crate::{card, card::app_path, card::dirs, card::read_capped};

/// A file of the newest release, as GitHub serves it.
macro_rules! released {
    ($($name:expr),*) => {
        concat!("https://github.com/", repository!(), "/releases/latest/download/" $(, $name)*)
    };
}

/// The version file as a release names it.
const VERSION_NAME: &str = "version.txt";
/// The newest release's version file.
pub const LATEST_URL: &str = released!("version.txt");
/// The newest release's package.
const PACKAGE_URL: &str = released!(lang::app_id!(), ".cia");
/// Most bytes of the version file.
pub(crate) const MAX_LATEST_BYTES: usize = 256;
/// When the app's newest version was last read.
pub const CHECKED_FILE: &str = app_path!("/", lang::app_id!(), ".checked");
const MAX_CHECKED_BYTES: u64 = 32;

/// The first field of `version.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Latest {
    pub version: String,
}

impl Latest {
    /// The first line's version; none when it is malformed.
    pub fn parse(text: &str) -> Option<Latest> {
        let version = text.lines().next()?.split('\t').next()?.trim();
        Version::parse(version).is_some().then(|| Latest { version: version.into() })
    }

    /// Where its release has `file`, if a tag spells it.
    fn tagged_url(&self, file: &str) -> Option<String> {
        let version = Version::parse(&self.version).filter(|version| version.to_string() == self.version)?;
        Some(format!(concat!("https://github.com/", repository!(), "/releases/download/v{}/{}"), version, file))
    }

    /// Its package; the newest release's if no tag spells it.
    pub fn package_url(&self) -> String {
        self.tagged_url(PACKAGE_NAME).unwrap_or_else(|| PACKAGE_URL.into())
    }

    pub fn is_newer_than(&self, running: &str) -> bool {
        Version::parse(&self.version) > Version::parse(running)
    }

    /// Its line in the log, beside the `running` version.
    pub fn note(&self, running: &str) -> Note {
        let note = if self.is_newer_than(running) { Note::app_available } else { Note::app_current };
        note(&self.version)
    }
}

/// The newest release and the signed file naming it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newest {
    pub latest: Latest,
    /// Its `version.txt`, which vouches for the package.
    pub proof: Signed,
}

impl Newest {
    /// The release `proof` names, when it reads.
    pub fn of(proof: Signed) -> Option<Newest> {
        let latest = Latest::parse(&String::from_utf8_lossy(&proof.file))?;
        Some(Newest { latest, proof })
    }
}

/// The newest release, once `key` signed its version file.
pub fn newest(key: &Key, fetch: &mut Fetch<'_>) -> Result<Newest, Failure> {
    let file = fetch(LATEST_URL, MAX_LATEST_BYTES)?;
    // One redirect less, and never a later release's signature.
    let tagged = Latest::parse(&String::from_utf8_lossy(&file)).and_then(|latest| latest.tagged_url(VERSION_NAME));
    let proof = check::signed(key, tagged.as_deref().unwrap_or(LATEST_URL), file, fetch)?;
    Newest::of(proof).ok_or_else(|| Published::Version.unreadable())
}

/// A failed version check's line in the log.
pub fn failure_note(failure: &Failure) -> Note {
    Note::app_check_failed(failure.fault())
}

/// When the newest version was last read; 0 for never.
pub fn last_checked(fs: &dyn Fs) -> u64 {
    card::put_back(fs, CHECKED_FILE).ok();
    let bytes = read_capped(fs, CHECKED_FILE, MAX_CHECKED_BYTES).unwrap_or_default();
    String::from_utf8_lossy(&bytes).trim().parse().unwrap_or(0)
}

/// Keeps `at` as the time the newest version was read.
pub fn keep_checked(fs: &dyn Fs, at: u64) -> io::Result<()> {
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, CHECKED_FILE, format!("{at}\n").as_bytes())
}

/// How the app's check ended: with news, or its failure.
pub fn ending(latest: Result<&Latest, &Fault>, running: &str) -> JobEnd {
    match latest {
        Ok(found) if found.is_newer_than(running) => JobEnd::Newer(found.version.clone()),
        Ok(_) => JobEnd::Done,
        Err(fault) => JobEnd::Failed(fault.clone()),
    }
}

#[cfg(test)]
mod tests {
    use lang::Language;

    use super::*;
    use crate::NAME;
    use crate::homebrew::fetch::FetchError;
    use crate::signature::RELEASE_KEY;
    use crate::signature::tests::{stand_in_key, stand_in_signature};

    const HASH: &str = "9F86D081884C7D659A2FEAA0C55AD015A3BF4F1B2B0B822CD15D6C15B0F00A08";

    fn latest(version: &str) -> Latest {
        Latest { version: version.into() }
    }

    #[test]
    fn the_version_file_starts_with_a_version() {
        let line = format!("0.22.0\t{HASH}\n");
        assert_eq!(Latest::parse(&line), Some(latest("0.22.0")));
        assert_eq!(Latest::parse(&format!(" v1.0 \t {HASH} \r\nmore")), Some(latest("v1.0")));
        let bad = ["", &format!("nightly\t{HASH}")];
        for text in bad {
            assert_eq!(Latest::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn only_a_higher_version_is_newer() {
        assert!(latest("0.22.0").is_newer_than("0.21.0"));
        assert!(latest("0.21.1").is_newer_than("0.21.0"));
        assert!(latest("1.0").is_newer_than("0.99.9"));
        assert!(!latest("0.21.0").is_newer_than("0.21.0"));
        assert!(!latest("0.20.9").is_newer_than("0.21.0"));
        assert!(latest("0.10.0").is_newer_than("0.9.0"));
    }

    #[test]
    fn the_log_names_the_newest_version() {
        let text = |note: Note| note.text(Language::DEFAULT.locale());
        assert_eq!(text(latest("0.22.0").note("0.21.0")), format!("Check {NAME} update: 0.22.0 available"));
        assert_eq!(text(latest("0.21.0").note("0.21.0")), format!("Check {NAME} update: 0.21.0 is the newest"));
        let answered = |host: Option<&str>| failure_note(&Failure::Answered(404, host.map(Into::into)));
        assert_eq!(text(answered(Some("github.com"))), format!("Check {NAME} update: GitHub answered an error (404)"));
        assert_eq!(text(answered(None)), format!("Check {NAME} update: site answered an error (404)"));
        assert_eq!(
            text(failure_note(&Failure::Unreachable(FetchError::TimedOut.fault()))),
            format!("Check {NAME} update: request timed out")
        );
    }

    #[test]
    fn the_app_check_ends_with_news_or_its_failure() {
        let unsigned = Failure::Unsigned.fault();
        assert_eq!(ending(Ok(&latest("0.22.0")), "0.21.0"), JobEnd::Newer("0.22.0".into()));
        assert_eq!(ending(Ok(&latest("0.21.0")), "0.21.0"), JobEnd::Done);
        assert_eq!(ending(Err(&unsigned), "0.21.0"), JobEnd::Failed(unsigned.clone()));
    }

    #[test]
    fn the_check_time_is_kept_on_the_card() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/latest-checked-unit");
        std::fs::remove_dir_all(&root).ok();
        let fs = crate::host::HostFs::new(&root).unwrap();
        assert_eq!(last_checked(&fs), 0);
        let times = [CHECKED_FILE, check::TABLE.checked, crate::games::check::TABLE.checked];
        assert!(times.into_iter().all(crate::storage::is_kept), "no visitor sets one");
        keep_checked(&fs, 1_795_700_000).unwrap();
        assert_eq!(last_checked(&fs), 1_795_700_000);
        let checked = root.join("3ds/kgb/kgb.checked");
        std::fs::rename(&checked, root.join(&card::aside_path(CHECKED_FILE)[1..])).unwrap();
        assert_eq!(last_checked(&fs), 1_795_700_000, "after a save cut short");
        std::fs::write(checked, "soon").unwrap();
        assert_eq!(last_checked(&fs), 0);
    }

    /// Answers the version file and, when given, its signature.
    fn release(file: &[u8], signature: Option<Vec<u8>>) -> impl FnMut(&str, usize) -> Result<Vec<u8>, Failure> {
        move |url, most| match url.strip_suffix(".sig") {
            Some(_) => check::read_at_most(signature.as_deref().ok_or(Failure::Answered(404, None))?, most),
            None if url == LATEST_URL => check::read_at_most(file, most),
            _ => Err(Failure::Answered(500, None)),
        }
    }

    #[test]
    fn only_a_signed_version_file_is_read() {
        let file = format!("0.30.0\t{HASH}\n").into_bytes();
        let signature = stand_in_signature(&file);
        let newest = |file: &[u8], signature: Option<Vec<u8>>| {
            newest(&stand_in_key(), &mut release(file, signature)).map(|newest| newest.latest)
        };
        assert_eq!(newest(&file, Some(signature.clone())), Ok(latest("0.30.0")));
        assert_eq!(newest(&file, None), Err(Failure::Unsigned));
        assert_eq!(newest(b"9.0.0\n", Some(signature.clone())), Err(Failure::BadSignature));
        let mut flipped = signature.clone();
        flipped[40] ^= 1;
        assert_eq!(newest(&file, Some(flipped)), Err(Failure::BadSignature));
        assert_eq!(newest(&file, Some(vec![0; 65])), Err(Failure::BadSignature));
        let kept = super::newest(&stand_in_key(), &mut release(&file, Some(signature.clone()))).unwrap();
        assert_eq!(kept.proof, Signed { file: file.clone(), signature: signature.clone() });
        assert_eq!(super::newest(&RELEASE_KEY, &mut release(&file, Some(signature))), Err(Failure::BadSignature));
        let junk = b"nightly\n";
        assert_eq!(newest(junk, Some(stand_in_signature(junk))), Err(Published::Version.unreadable()));
        let mut gone = |_: &str, _: usize| Err(Failure::Answered(404, None));
        assert_eq!(super::newest(&stand_in_key(), &mut gone), Err(Failure::Answered(404, None)));
    }

    /// What a check asks for when it reads `file`.
    fn asked(file: &[u8]) -> Vec<String> {
        let mut asked = Vec::new();
        let mut fetch = |url: &str, most: usize| {
            asked.push(url.to_string());
            release(file, Some(stand_in_signature(file)))(url, most)
        };
        newest(&stand_in_key(), &mut fetch).ok();
        asked
    }

    #[test]
    fn the_signature_comes_from_the_release_just_named() {
        let signature = |version: &str| {
            format!("https://github.com/haritos90/kgb-3ds/releases/download/v{version}/version.txt.sig")
        };
        for (file, version) in [("0.39.10\t", "0.39.10"), (" 1.0.0 \r\n", "1.0.0"), ("99.0.0\t../..\n2.0.0", "99.0.0")]
        {
            assert_eq!(asked(file.as_bytes()), [LATEST_URL.to_string(), signature(version)], "{file:?}");
        }
    }

    #[test]
    fn the_package_comes_from_the_release_named() {
        for version in ["0.39.10", "1.0.0", "4294967295.0.15"] {
            let wanted = format!("https://github.com/haritos90/kgb-3ds/releases/download/v{version}/kgb.cia");
            assert_eq!(latest(version).package_url(), wanted);
        }
    }

    #[test]
    fn a_version_no_tag_spells_reaches_no_address() {
        let spelled = ["v1.0.0", "1.0", "1", "01.0.0", "1.0.0.1", "1.0.0-rc1", "1.0.0/../../x", "1.0.0?x", "1.0.0%2e"];
        let unread = ["nightly", "", "\n1.0.0", "..", "1.0.4294967296", "Version 1.0.0", "1.0.\u{661}"];
        for version in spelled.into_iter().chain(unread) {
            let latest = [LATEST_URL.to_string(), format!("{LATEST_URL}.sig")];
            let file = format!("{version}\t{HASH}\n");
            assert_eq!(asked(file.as_bytes()), latest, "{version:?}");
            let package = Latest::parse(&file).map(|latest| latest.package_url());
            assert!(package.is_none_or(|url| url == PACKAGE_URL), "{version:?}");
        }
        assert_eq!(asked(b"1.0.0\xFF\n")[1], format!("{LATEST_URL}.sig"));
    }

    #[test]
    fn a_refused_signature_has_its_own_line() {
        let text = |failure: Failure| failure_note(&failure).text(Language::DEFAULT.locale());
        assert_eq!(text(Failure::Unsigned), format!("Check {NAME} update: published file unsigned"));
        assert_eq!(text(Failure::BadSignature), format!("Check {NAME} update: published signature wrong"));
    }
}
