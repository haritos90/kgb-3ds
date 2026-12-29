//! Paths whose every change needs keys of its own.

use std::cmp::Ordering;

use super::{Change, Located, Storage, locate};
use crate::card::{self, TITLE_DATA};
use crate::paths;

/// Keys in a sequence, by risk.
const SYSTEM_KEYS: usize = 6;
/// The fewest keys a sequence asks.
pub const TWL_SYSTEM_KEYS: usize = 5;

/// Why a path is guarded; the strongest comes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protection {
    /// The DSi system's own files, on TWL NAND.
    TwlSystem,
    TitleDatabase,
    /// Unique to this console, lost for good once changed.
    ConsoleUnique,
}

impl Protection {
    /// Keys in its sequence.
    pub fn keys(self) -> usize {
        match self {
            Protection::TwlSystem => TWL_SYSTEM_KEYS,
            Protection::TitleDatabase | Protection::ConsoleUnique => SYSTEM_KEYS,
        }
    }
}

/// How far an entry's guard reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// The path, and the folders holding it.
    Itself,
    /// Also everything inside it.
    Inside,
}

/// What of an entry the network never reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unsent {
    Nothing,
    /// A file of its name, anywhere in NAND.
    Named,
    /// All inside it, in any spelling of its place.
    Inside,
}

struct Guarded {
    storage: Storage,
    /// Inside the storage, such as `rw/sys/SecureInfo_A`.
    path: &'static str,
    reach: Reach,
    protection: Protection,
    unsent: Unsent,
}

impl Guarded {
    /// Identifies this console: never read over the network.
    const fn identifying(self) -> Guarded {
        Guarded { unsent: Unsent::Named, ..self }
    }

    /// Everything inside is guarded and never sent.
    const fn unsent_inside(self) -> Guarded {
        Guarded { reach: Reach::Inside, unsent: Unsent::Inside, ..self }
    }
}

/// A step standing for any one name: the ID0 folder.
const ANY: &str = "*";

const fn ctr(path: &'static str, protection: Protection) -> Guarded {
    Guarded { storage: Storage::CtrNand, path, reach: Reach::Itself, protection, unsent: Unsent::Nothing }
}

/// A DSi-side file of this console's own.
const fn twl_file(path: &'static str) -> Guarded {
    let protection = Protection::ConsoleUnique;
    Guarded { storage: Storage::TwlNand, path, reach: Reach::Itself, protection, unsent: Unsent::Nothing }
}

const fn twl(path: &'static str) -> Guarded {
    let protection = Protection::TwlSystem;
    Guarded { storage: Storage::TwlNand, path, reach: Reach::Inside, protection, unsent: Unsent::Nothing }
}

/// Letters compare in either case, as FAT does.
const GUARDED: [Guarded; 29] = [
    ctr("rw/sys/SecureInfo_A", Protection::ConsoleUnique).identifying(),
    ctr("rw/sys/SecureInfo_B", Protection::ConsoleUnique).identifying(),
    // Read in place of SecureInfo_A when present.
    ctr("rw/sys/SecureInfo_C", Protection::ConsoleUnique).identifying(),
    ctr("rw/sys/LocalFriendCodeSeed_A", Protection::ConsoleUnique).identifying(),
    ctr("rw/sys/LocalFriendCodeSeed_B", Protection::ConsoleUnique).identifying(),
    ctr("private/movable.sed", Protection::ConsoleUnique).identifying(),
    ctr("ro/sys/HWCAL0.dat", Protection::ConsoleUnique).identifying(),
    ctr("ro/sys/HWCAL1.dat", Protection::ConsoleUnique).identifying(),
    ctr("dbs/ticket.db", Protection::TitleDatabase).identifying(),
    // System saves; one holds the Wi-Fi passwords and parental PIN.
    ctr("data/*/sysdata", Protection::ConsoleUnique).unsent_inside(),
    ctr("dbs/certs.db", Protection::TitleDatabase),
    ctr("dbs/title.db", Protection::TitleDatabase),
    ctr("dbs/import.db", Protection::TitleDatabase),
    ctr("dbs/tmp_t.db", Protection::TitleDatabase).identifying(),
    ctr("dbs/tmp_i.db", Protection::TitleDatabase),
    ctr("dbs", Protection::TitleDatabase),
    ctr("private", Protection::TitleDatabase),
    ctr("rw/sys", Protection::TitleDatabase),
    ctr("ro/sys", Protection::TitleDatabase),
    // Factory logs: the assembly date, the first firmware.
    twl_file("sys/log/inspect.log").identifying(),
    twl_file("sys/log/product.log").identifying(),
    // The DSi side's hardware info, settings and key file.
    twl_file("sys/HWINFO_S.dat").identifying(),
    twl_file("sys/HWINFO_N.dat").identifying(),
    twl_file("shared1/TWLCFG0.dat").identifying(),
    twl_file("shared1/TWLCFG1.dat").identifying(),
    twl_file("sys/dev.kp").identifying(),
    twl("sys"),
    twl("shared1"),
    twl("shared2"),
];

/// A guarded path a change reaches, and its guard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protected {
    /// As the change names it.
    pub path: String,
    pub protection: Protection,
}

fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|part| !part.is_empty())
}

/// Whether `outer` is `inner` or a folder holding it.
fn leads(outer: &str, inner: &str) -> bool {
    parts(outer).count() <= parts(inner).count()
        && parts(outer).zip(parts(inner)).all(|(outer_part, inner_part)| outer_part.eq_ignore_ascii_case(inner_part))
}

/// Paths `change` writes or removes, each with all it holds.
#[optimize(size)]
fn touched(change: &Change) -> Vec<String> {
    let placed = |sources: &[String], target: &str| -> Vec<String> {
        sources.iter().map(|source| paths::join(target, paths::name(source))).collect()
    };
    match change {
        Change::Delete { paths, .. } => paths.clone(),
        Change::Copy { sources, target, .. } => placed(sources, target),
        Change::Move { sources, target, .. } => [sources.clone(), placed(sources, target)].concat(),
        Change::Rename { from, to } => vec![from.clone(), to.clone()],
        Change::NewFolder { path } | Change::NewFile { path } | Change::SaveEdit { path, .. } => vec![path.clone()],
        Change::Extract { archive, how } => {
            let removed = how.deletes_after.then(|| archive.clone());
            [how.destination(archive)].into_iter().chain(removed).collect()
        }
        Change::Install { paths, deletes_source: remove } => {
            if *remove {
                paths.clone()
            } else {
                Vec::new()
            }
        }
    }
}

/// The guard on `path`; the strongest when it is unusual.
fn protection_of(path: &str) -> Option<Protection> {
    let is_plain = |found: &Located<'_>| !(found.storage.is_nand() && climbs(found.within));
    let Some(found) = locate(path).filter(is_plain) else { return Some(Protection::ConsoleUnique) };
    let reaches = |guarded: &&Guarded| {
        standing(found.within, guarded.path).is_some_and(|order| order.is_le() || guarded.reach == Reach::Inside)
    };
    let placed = GUARDED.iter().filter(|guarded| guarded.storage == found.storage).filter(reaches);
    // A file never sent is guarded wherever it lies.
    placed.map(|guarded| guarded.protection).max().max(unsent(path))
}

/// The strongest guard among the paths `change` reaches.
#[optimize(size)]
pub fn protection(change: &Change) -> Option<Protected> {
    let guarded = |path: String| protection_of(&path).map(|protection| Protected { path, protection });
    touched(change).into_iter().filter_map(guarded).max_by_key(|found| found.protection)
}

/// Whether `change` writes or removes inside the card's title data.
pub fn changes_title_data(change: &Change) -> bool {
    let inside = |path: &String| {
        locate(path).is_some_and(|found| found.storage == Storage::Sd && leads(TITLE_DATA, found.within))
    };
    touched(change).iter().any(inside)
}

/// Separators, and letters a file system may take for one.
const SEPARATORS: [char; 5] = ['/', '\\', '\u{FF0F}', '\u{FF3C}', '\u{A5}'];

/// Path steps, split as the console may walk them.
fn steps(path: &str) -> Vec<&str> {
    // Only dots and spaces: here, or a climb `climbs` catches.
    path.split(SEPARATORS).filter(|step| !loosely(step).trim_matches(['.', ' ']).is_empty()).collect()
}

/// Whether a step may climb, as `．．` does folded.
#[optimize(size)]
fn climbs(path: &str) -> bool {
    let is_climb = |step: String| step.matches('.').count() > 1 && step.trim_matches(['.', ' ']).is_empty();
    path.split(SEPARATORS).map(loosely).any(is_climb)
}

/// `text` folded, wide forms plain, other letters not ASCII gone.
#[optimize(size)]
fn loosely(text: &str) -> String {
    let mut out = String::new();
    for letter in paths::fold(text).chars() {
        match letter {
            '\u{FF01}'..='\u{FF5E}' => {
                if let Some(plain) = char::from_u32(u32::from(letter) - 0xFEE0) {
                    out.push(plain);
                }
            }
            _ if letter.is_whitespace() => out.push(' '),
            // The names are ASCII: marks and unseen letters go too.
            _ if letter.is_ascii() => out.push(letter),
            _ => {}
        }
    }
    out
}

/// Whether `name` or what it was made from is `wanted`.
fn stands_for(name: &str, wanted: &str) -> bool {
    let wanted = loosely(wanted);
    let stem = paths::stem(&wanted);
    // Cut for a number, a name keeps only its start.
    let is_cut = paths::units(name) + 1 >= paths::MAX_NAME_UNITS;
    let is_wanted = |stage: String| {
        // Hidden marks leave their leading dot.
        let stage = stage.trim_end_matches(['.', ' ']).trim_start_matches('.');
        // A digest may stand for any name.
        stage == wanted || card::is_digest(stage) || (is_cut && stage.starts_with(stem))
    };
    card::peeled(&loosely(name)).any(is_wanted)
}

/// Whether `name` may be FAT's unnumbered short name for `wanted`.
fn may_be_untailed(name: &str, wanted: &str) -> bool {
    let squashed =
        |text: &str| -> String { loosely(text).chars().filter(|letter| !matches!(letter, '.' | ' ')).collect() };
    let name = loosely(name);
    let name = name.trim_end_matches(['.', ' ']);
    let (primary, extension) = name.split_once('.').unwrap_or((name, ""));
    let is_shaped = primary.chars().count() <= 8 && extension.chars().count() <= 3 && !extension.contains('.');
    let basis: String = squashed(wanted).chars().take(8).collect();
    // A copy's number follows the stem: `ticket (2).db`.
    let stem = squashed(wanted.rsplit_once('.').map_or(wanted, |(stem, _)| stem));
    let numbered = primary.strip_prefix(stem.as_str()).and_then(|rest| rest.strip_prefix('('));
    let is_numbered = numbered.is_some_and(|rest| {
        let after = rest.trim_start_matches(|letter: char| letter.is_ascii_digit());
        // Cut at eight letters, or whole with its closing bracket.
        (after.is_empty() && primary.chars().count() == 8) || (after.starts_with(')') && after.len() < rest.len())
    });
    is_shaped && (primary == basis || is_numbered)
}

/// Whether the file system may take `name` for `wanted`.
#[optimize(size)]
fn may_name(name: &str, wanted: &str) -> bool {
    paths::is_short_name(&loosely(name)) || stands_for(name, wanted) || may_be_untailed(name, wanted)
}

/// How `path` stands to `guarded`, each step naming its part.
#[optimize(size)]
fn standing(path: &str, guarded: &str) -> Option<Ordering> {
    let walked = steps(path);
    let is_named = walked.iter().zip(parts(guarded)).all(|(name, wanted)| wanted == ANY || may_name(name, wanted));
    // Less holds it, Equal is it, Greater lies inside.
    is_named.then(|| walked.len().cmp(&parts(guarded).count()))
}

/// Identifying entries and `path`'s place, when it is on NAND.
fn identifying_at(path: &str) -> Option<(impl Iterator<Item = &'static Guarded>, &str)> {
    // Either NAND part: copies in the other are refused too.
    let found = locate(path).filter(|found| found.storage.is_nand())?;
    Some((GUARDED.iter().filter(|guarded| guarded.unsent != Unsent::Nothing), found.within))
}

/// The guard of the never-sent file `path` may be.
fn unsent(path: &str) -> Option<Protection> {
    let (identifying, within) = identifying_at(path)?;
    let name = steps(within).pop()?;
    let is_unsent = |guarded: &&Guarded| match guarded.unsent {
        // By name at any depth: copies and moved folders too.
        Unsent::Named => may_name(name, paths::name(guarded.path)),
        Unsent::Inside => standing(within, guarded.path).is_some_and(Ordering::is_gt),
        Unsent::Nothing => false,
    };
    identifying.filter(is_unsent).map(|guarded| guarded.protection).max()
}

/// Whether `path` may be a file the network never gets.
pub fn is_identifying(path: &str) -> bool {
    identifying_at(path).is_some_and(|(_, within)| climbs(within)) || unsent(path).is_some()
}

/// Whether `path` is one, or a folder on their path.
pub fn holds_identifying(path: &str) -> bool {
    let Some((mut identifying, within)) = identifying_at(path) else { return false };
    is_identifying(path) || identifying.any(|guarded| standing(within, guarded.path).is_some_and(Ordering::is_le))
}

#[cfg(test)]
mod tests;
