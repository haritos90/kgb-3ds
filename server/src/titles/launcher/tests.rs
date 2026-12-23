use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::homebrew::tests::app;
use crate::host::HostFs;
use crate::titles::homebrew::tests::program_by;

/// 2026-11-20, and 2016-01-01.
const LATE: u64 = 1_795_132_800;
const EARLY: u64 = 1_451_606_400;

struct Card {
    root: PathBuf,
    fs: HostFs,
}

impl Card {
    fn new(name: &str) -> Card {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/launcher-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        Card { fs: HostFs::new(&root).unwrap(), root }
    }

    /// Reads a launcher of `bytes` written at `written`.
    fn read(&self, bytes: &[u8], written: u64, known: Option<&Launcher>) -> Option<Launcher> {
        let at = self.root.join("boot.3dsx");
        std::fs::write(&at, bytes).unwrap();
        let file = std::fs::File::options().write(true).open(&at).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(written)).unwrap();
        Launcher::read(&self.fs, known)
    }
}

/// How the launcher `title` stands, listed as `version`.
fn told(title: &str, version: &str, is_listed: bool, written: u64) -> (Standing, Option<String>) {
    let card = Card::new(if is_listed { "listed" } else { "other" });
    let launcher = card.read(&program_by("hbmenu team", title, 1), written, None).unwrap();
    let listed = if is_listed { launcher.hash[..32].to_string() } else { "0".repeat(32) };
    let told = launcher.told(&Release { launcher: listed.into(), ..app("3ds-hbmenu", version, "2026-05-01") });
    assert_eq!(told.is_listed, is_listed);
    (told.standing, told.version)
}

#[test]
fn a_launcher_is_known_by_its_title_then_its_publisher() {
    let of = |title, publisher| named(title, publisher);
    let known = |app, version: &str| Some((app, version.to_string()));
    assert_eq!(of("Homebrew Menu v2.4.4", "hbmenu team"), known("3ds-hbmenu", "v2.4.4"));
    assert_eq!(of("Homebrew Menu v2.4.2", "Alexyo21"), known("The Pirate Launcher", "v2.4.2"));
    assert_eq!(of("homebrew menu", "Team, ALEXYO21 and others"), known("The Pirate Launcher", ""));
    assert_eq!(of("GridLauncher v140", "Alexyo21"), known("GridLauncher", "v140"));
    for (title, publisher) in
        [("Lumen Menu v1", "hbmenu team"), ("My Homebrew Menu", ""), ("Homebrew", ""), ("", "Alexyo21")]
    {
        assert_eq!(of(title, publisher), None, "{title}");
    }
}

#[test]
fn the_listed_file_is_current_and_shows_the_listed_version_or_its_own() {
    let current = |version: &str| (Standing::Current, Some(version.to_string()));
    assert_eq!(told("Homebrew Menu v2.4.4", "v2.4.4-c", true, EARLY), current("v2.4.4-c"));
    assert_eq!(told("Homebrew Menu", "v2.4.4", true, EARLY), current("v2.4.4"), "its name states none");
    assert_eq!(told("Homebrew Menu v2.4.2", "v2.4.3", true, EARLY), current("v2.4.2"), "its name states another");
}

#[test]
fn another_file_is_told_by_the_version_in_its_name_else_its_day() {
    let of = |title, written| told(title, "v2.4.4", false, written);
    assert_eq!(of("Homebrew Menu v2.4.3", LATE), (Standing::Outdated, Some("v2.4.3".into())));
    assert_eq!(of("Homebrew Menu v2.4.4", EARLY), (Standing::Current, Some("v2.4.4".into())));
    assert_eq!(of("Homebrew Menu v2.5", EARLY), (Standing::Current, Some("v2.5".into())));
    assert_eq!(
        [of("Homebrew Menu", EARLY), of("Homebrew Menu", LATE)],
        [(Standing::Outdated, None), (Standing::Current, None)]
    );
}

#[test]
fn a_row_without_a_hash_lists_no_file() {
    let launcher = Card::new("no-hash").read(&program_by("", "Homebrew Menu v1", 1), LATE, None).unwrap();
    let told = launcher.told(&app("3ds-hbmenu", "v2", "2026-05-01"));
    assert_eq!(told, Told { standing: Standing::Outdated, version: Some("v1".into()), is_listed: false });
}

#[test]
fn a_launcher_is_read_again_only_when_its_size_or_day_changed() {
    let card = Card::new("again");
    let program = |fill| program_by("", "Homebrew Menu v1", fill);
    let first = card.read(&program(1), LATE, None).unwrap();
    assert_eq!(first.hash, hex(&digest_of(&card.fs, LAUNCHER_FILE).unwrap()));
    let read = |bytes: &[u8], written, known| card.read(bytes, written, Some(known)).unwrap().hash;
    assert_eq!(read(&program(2), LATE, &first), first.hash, "taken as the same file");
    assert_ne!(read(&program(2), LATE + 2, &first), first.hash);
    assert_ne!(read(&[program(2), vec![3]].concat(), LATE, &first), first.hash);
    let unread = Launcher { hash: String::new(), ..first.clone() };
    assert_eq!(read(&program(1), LATE, &unread), first.hash, "one that did not read is tried again");
}

#[test]
fn another_program_or_none_is_no_launcher() {
    let card = Card::new("none");
    assert_eq!(Launcher::read(&card.fs, None), None);
    let known = card.read(&program_by("", "Homebrew Menu v1", 1), LATE, None).unwrap();
    assert_eq!(card.read(&program_by("", "Lumen", 1), LATE + 2, Some(&known)), None);
    assert_eq!(card.read(b"no program", LATE, None), None);
}
