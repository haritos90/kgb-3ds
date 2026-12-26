//! What the homebrew table says of an app or file.

use std::cmp::Ordering;

use super::Release;
use crate::time;
use crate::title_id;
use crate::version::Version;

/// The unique ID's place in a title ID's low half.
const UNIQUE_SHIFT: u32 = 8;
const UNIQUE_MASK: u32 = 0xF_FFFF;

/// The part of a title ID that Universal-DB lists.
pub fn unique_id(title: u64) -> u32 {
    (title_id::low(title) >> UNIQUE_SHIFT) & UNIQUE_MASK
}

/// Equal, ignoring case.
pub fn is_same_text(before: &str, after: &str) -> bool {
    before.chars().flat_map(char::to_lowercase).eq(after.chars().flat_map(char::to_lowercase))
}

/// Whether `release` lists the title.
pub fn lists_title(release: &Release, title: u64) -> bool {
    lists(&release.ids, title)
}

/// Whether `ids` hold the title; DSiWare by full ID.
pub fn lists(ids: &[u64], title: u64) -> bool {
    // Universal-DB may list every bit above the variation.
    let listed = [u64::from(unique_id(title)), u64::from(title_id::low(title) >> UNIQUE_SHIFT)];
    ids.iter().any(|id| *id == title || (!title_id::is_dsiware(title) && listed.contains(id)))
}

/// The first release listing the title.
pub fn release_of_app(releases: &[Release], title: u64) -> Option<usize> {
    releases.iter().position(|release| lists_title(release, title))
}

/// An app or file: its name and release.
#[derive(Clone, Copy, Debug)]
pub struct Named<'a> {
    pub name: &'a str,
    pub release: Option<usize>,
}

/// One app: the same release, else the same name.
pub fn is_same_app(app: Named, file: Named) -> bool {
    match (app.release, file.release) {
        (Some(one), Some(other)) => one == other,
        _ => is_same_text(app.name, file.name),
    }
}

/// What Universal-DB says of a homebrew row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    /// Unlisted, or before any list.
    #[default]
    Unknown,
    Current,
    /// A newer release is out.
    Outdated,
}

/// A release's version beside an installed title's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    Same,
    Newer,
    Older,
    /// Numbered another way: the two do not compare.
    Apart,
}

/// The numbers a release leads with, digit by digit.
fn digits(text: &str) -> impl Iterator<Item = char> + '_ {
    let numbers = text.trim().trim_start_matches(['v', 'V']);
    numbers.chars().take_while(|character| character.is_ascii_digit() || *character == '.').filter(char::is_ascii_digit)
}

/// The version `text` states plainly: digits, or `v` and digits.
fn plain(text: &str) -> Option<Version> {
    let numbers = text.trim().trim_start_matches(['v', 'V']);
    Version::parse(numbers).filter(|_| numbers.starts_with(|character: char| character.is_ascii_digit()))
}

/// The version a title could carry, as `text` states it.
pub fn comparable(text: &str) -> Option<Version> {
    plain(text).filter(|version| version.to_title().is_some())
}

fn beside(release: &str, installed: Version) -> Beside {
    let Some(newest) = plain(release) else { return Beside::Apart };
    if newest == installed {
        return Beside::Same;
    }
    // No title holds it: the same digits, grouped anew.
    if newest.to_title().is_none() {
        let own = format!("{}{}{}", installed.major, installed.minor, installed.micro);
        return if digits(release).eq(own.chars()) { Beside::Same } else { Beside::Apart };
    }
    if newest > installed { Beside::Newer } else { Beside::Older }
}

/// By days alone, for a number that every version shares.
fn by_day(release: &Release, installed_on: Option<u64>) -> Standing {
    match installed_on.zip(time::parse_day(&release.released)) {
        None => Standing::Unknown,
        Some((on, day)) if on < day => Standing::Outdated,
        Some(_) => Standing::Current,
    }
}

/// Whether the number in `release`'s package is its version.
pub fn is_numbered(release: &Release) -> bool {
    let own = release.packed.and_then(Version::of_app);
    own.is_none_or(|own| beside(&release.version, own) == Beside::Same)
}

/// Whether `installed` is the version `text` names.
pub fn is_named(text: &str, installed: Version) -> bool {
    beside(text, installed) == Beside::Same
}

/// Whether the title's number tells how it stands, no day.
pub fn is_told(release: &Release, title: u64, installed: u16) -> bool {
    if title_id::is_dsiware(title) {
        return false;
    }
    match release.packed {
        Some(packed) if installed == packed => is_numbered(release),
        // The number is of one package: another has its own.
        Some(_) => release.ids.len() < 2 && release.called.len() < 2,
        // Many authors never raise it, or number apart.
        None => Version::of_app(installed).is_some_and(|own| is_named(&release.version, own)),
    }
}

/// An installed app: by number where comparable, else by date.
pub fn app_standing(release: Option<&Release>, title: u64, installed: u16, installed_on: Option<u64>) -> Standing {
    let Some(release) = release.filter(|_| !title_id::is_dsiware(title)) else { return Standing::Unknown };
    if let Some(packed) = release.packed {
        return match installed.cmp(&packed) {
            Ordering::Less => Standing::Outdated,
            Ordering::Equal if !is_numbered(release) => by_day(release, installed_on),
            Ordering::Equal | Ordering::Greater => Standing::Current,
        };
    }
    let version = Version::of_app(installed);
    let beside = version.map_or(Beside::Apart, |installed| beside(&release.version, installed));
    let is_older = || installed_on.zip(time::parse_day(&release.released)).is_some_and(|(on, day)| on < day);
    match beside {
        Beside::Newer => Standing::Outdated,
        Beside::Apart if is_older() => Standing::Outdated,
        // Without a version of its own, nothing more is known.
        Beside::Apart if version.is_none() => Standing::Unknown,
        Beside::Same | Beside::Older | Beside::Apart => Standing::Current,
    }
}

/// Whether `release`'s version compares with one read from a file.
pub fn has_number(release: &Release) -> bool {
    Version::parse(&release.version).is_some()
}

/// Outdated when the release's version is newer than `installed`.
pub fn version_standing(release: Option<&Release>, installed: Version) -> Standing {
    let newest = release.map(|release| Version::parse(&release.version));
    match newest {
        None => Standing::Unknown,
        Some(Some(newest)) if newest > installed => Standing::Outdated,
        Some(_) => Standing::Current,
    }
}

/// Outdated when written before the release; files carry only dates.
pub fn file_standing(release: Option<&Release>, written: Option<u64>) -> Standing {
    let Some(release) = release else { return Standing::Unknown };
    let day = time::parse_day(&release.released);
    if written.zip(day).is_some_and(|(written, day)| written < day) { Standing::Outdated } else { Standing::Current }
}
