//! The homebrew table's apps on the console, and their age.

use super::homebrew::{self, HomebrewFile};
use super::rows::{self, News, Row, Section};
use super::title_type;
use crate::card::dirs;
use crate::homebrew::standing::{self, Standing};
use crate::homebrew::{Release, words};
use crate::paths;
use crate::platform::Fs;
use crate::state::Transfer;

/// What the Titles scan reads by itself.
const SCANNED: &str = "3dsx";

/// What shows an app is on the console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    /// An installed title, by its ID.
    Title(u64),
    /// Luma3DS, running.
    Running,
    /// A `.3dsx` or FIRM file the scan read.
    Scanned(String),
    /// Another path its row names.
    Path(String),
}

/// Proofs from best to worst: by version, then by day.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Title,
    /// A version read from the app's own file.
    Read,
    Dated,
}

/// A proof, its rank and what it says.
struct Shown {
    proof: Proof,
    rank: Rank,
    standing: Standing,
    /// The version it tells, when it tells one.
    version: Option<String>,
}

impl Shown {
    fn dated(proof: Proof, release: &Release, written: Option<u64>) -> Shown {
        Shown { proof, rank: Rank::Dated, standing: standing::file_standing(Some(release), written), version: None }
    }
}

/// An app of the table found on the console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// Its place in the table.
    pub release: usize,
    pub proofs: Vec<Proof>,
    /// From the best proofs; any outdated one counts.
    pub standing: Standing,
    /// The installed version; a dated file tells none.
    pub version: Option<String>,
}

/// A path a row names, found on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Placement {
    release: usize,
    path: String,
    /// Seconds since 1970, when the card tells.
    written: Option<u64>,
}

/// The table's paths found that no Titles scan reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed(Vec<Placement>);

impl Placed {
    /// Looks for each path `releases` name, until `job` is cancelled.
    pub fn read(fs: &dyn Fs, releases: &[Release], job: &Transfer) -> Placed {
        let named = releases.iter().enumerate().flat_map(|(release, row)| {
            let paths = row.files.iter().filter_map(|file| words::card_path(file));
            paths.filter(|path| !is_scanned(path)).map(move |path| (release, path))
        });
        let found = named.take_while(|_| !job.is_cancelled()).filter_map(|(release, path)| {
            let written = fs.stat(&path).ok()?.mtime;
            Some(Placement { release, path, written })
        });
        Placed(found.collect())
    }
}

/// The table `rows` got their news from, or another.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    Own,
    Other,
}

/// The apps of `releases` that `rows` or the card show.
pub fn found(placed: &Placed, rows: &[Row], releases: &[Release]) -> Vec<Installed> {
    each(placed, rows, releases, Table::Own)
}

/// As `found`, for releases the rows were not made with.
pub fn found_of_another(placed: &Placed, rows: &[Row], releases: &[Release]) -> Vec<Installed> {
    each(placed, rows, releases, Table::Other)
}

fn each(placed: &Placed, rows: &[Row], releases: &[Release], table: Table) -> Vec<Installed> {
    let each = releases.iter().enumerate().filter_map(|(at, release)| {
        // A row's news counts places in its own table.
        let own = (table == Table::Own).then_some(at);
        let mut proofs: Vec<Shown> = rows.iter().filter_map(|row| from_row(row, own, release)).collect();
        for placement in placed.0.iter().filter(|placement| placement.release == at) {
            if !is_shown(&placement.path, &proofs) {
                proofs.push(Shown::dated(Proof::Path(placement.path.clone()), release, placement.written));
            }
        }
        installed(at, proofs)
    });
    each.collect()
}

/// What `row` proves of `release`, `own` in the rows' table.
fn from_row(row: &Row, own: Option<usize>, release: &Release) -> Option<Shown> {
    let is_its = |news: &News| own.is_some() && news.release == own;
    match row {
        // Two apps may share an ID, or a file's name.
        Row::Title { family, .. } => {
            let is_listed = row.section() == Section::Homebrew && standing::lists_title(release, family.id);
            is_listed.then(|| Shown {
                proof: Proof::Title(family.id),
                rank: Rank::Title,
                standing: rows::family_standing(Some(release), family),
                version: title_type::installed_version(family).map(|version| version.to_string()),
            })
        }
        Row::File { file, news } => {
            let is_listed = is_its(news) || homebrew::lists_file(release, file.file_name());
            is_listed.then(|| scanned(file, release))
        }
        Row::Firm { firm, news } if is_its(news) => {
            let version = firm.version().map(|version| version.to_string());
            Some(Shown {
                proof: firm.file().map_or(Proof::Running, |file| Proof::Scanned(file.path.clone())),
                rank: if version.is_some() { Rank::Read } else { Rank::Dated },
                standing: news.standing,
                version,
            })
        }
        Row::Firm { .. } | Row::Section { .. } | Row::Rom { .. } => None,
    }
}

fn scanned(file: &HomebrewFile, release: &Release) -> Shown {
    Shown::dated(Proof::Scanned(file.path.clone()), release, file.written)
}

/// Whether a scanned proof already names `path`.
fn is_shown(path: &str, proofs: &[Shown]) -> bool {
    proofs.iter().any(|shown| matches!(&shown.proof, Proof::Scanned(seen) if paths::is_same(seen, path)))
}

/// The release at `release`, when any proof shows it.
fn installed(release: usize, proofs: Vec<Shown>) -> Option<Installed> {
    let best = proofs.iter().map(|shown| shown.rank).min()?;
    let deciding = || proofs.iter().filter(|shown| shown.rank == best);
    let standing = deciding().map(|shown| shown.standing).fold(Standing::Unknown, worse);
    let version = deciding().find_map(|shown| shown.version.clone());
    let proofs = proofs.into_iter().map(|shown| shown.proof).collect();
    Some(Installed { release, proofs, standing, version })
}

/// Whether the Titles scan reads the file at `path` itself.
fn is_scanned(path: &str) -> bool {
    let is_reached = paths::is_same(paths::parent(path), dirs::HOMEBREW) || homebrew::folder_of(path).is_some();
    is_reached && paths::has_extension(path, &[SCANNED])
}

/// Outdated over current over unknown.
fn worse(one: Standing, other: Standing) -> Standing {
    match (one, other) {
        (Standing::Outdated, _) | (_, Standing::Outdated) => Standing::Outdated,
        (Standing::Current, _) | (_, Standing::Current) => Standing::Current,
        _ => Standing::Unknown,
    }
}

#[cfg(test)]
mod tests;
