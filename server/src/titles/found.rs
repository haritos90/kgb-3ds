//! The homebrew table's apps on the console, and their age.

use std::collections::{HashMap, HashSet};

use super::homebrew::{self, HomebrewFile};
use super::launcher::{self, Launcher};
use super::ready::Readiness;
use super::rows::{self, News, Row, Section};
use super::{Family, title_type};
use crate::card::dirs;
use crate::firm::{self, Firm};
use crate::homebrew::standing::{self, Standing};
use crate::homebrew::{Release, known, words};
use crate::paths;
use crate::platform::Fs;
use crate::state::Transfer;
use crate::title_id::Kind;

/// What the Titles scan reads by itself.
const SCANNED: &str = "3dsx";

/// Most paths looked for on behalf of one added store.
const MOST_ADDED: usize = 2048;

/// Card paths and file names that several rows name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shared {
    paths: HashSet<String>,
    /// Names in the homebrew folder, where a file may move.
    names: HashSet<String>,
}

/// What more than one of `rows` names, folded.
fn repeated<T: AsRef<str>, R: Iterator<Item = T>>(rows: impl Iterator<Item = R>) -> HashSet<String> {
    let mut last: HashMap<String, usize> = HashMap::new();
    let mut found = HashSet::new();
    for (at, row) in rows.enumerate() {
        for text in row {
            let text = paths::fold(text.as_ref());
            if last.insert(text.clone(), at).is_some_and(|before| before != at) {
                found.insert(text);
            }
        }
    }
    found
}

impl Shared {
    pub fn of(releases: &[Release]) -> Shared {
        let paths = releases.iter().map(|row| row.files.iter().filter_map(|file| words::card_path(file)));
        Shared { paths: repeated(paths), names: repeated(releases.iter().map(Release::homebrew_names)) }
    }

    /// Whether the file `row` shows is named by several rows.
    fn has(&self, row: &Row) -> bool {
        let holds = |all: &HashSet<String>, text: &str| all.contains(&paths::fold(text));
        match row {
            Row::File { file, .. } => holds(&self.names, file.file_name()),
            Row::Firm { firm, .. } => firm.file().is_some_and(|file| holds(&self.paths, &file.path)),
            Row::Title { .. } | Row::Section { .. } | Row::Rom { .. } => false,
        }
    }
}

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

impl Proof {
    /// The title it names.
    pub fn title(&self) -> Option<u64> {
        if let Proof::Title(id) = self { Some(*id) } else { None }
    }
}

/// Proofs from best to worst: by version, then by day.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Title,
    /// A version read from the app's own file.
    Read,
    Dated,
}

/// What tells an app's version, or how it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Its installed title.
    Title,
    /// Its file, or the program that runs.
    File,
    /// The Store's note alone.
    Record,
}

impl Source {
    /// Its key in the API.
    pub fn key(self) -> &'static str {
        match self {
            Source::Title => "title",
            Source::File => "file",
            Source::Record => "record",
        }
    }
}

/// A proof, its rank and what it says.
struct Shown {
    proof: Proof,
    rank: Rank,
    standing: Standing,
    /// The version it tells, when it tells one.
    version: Option<String>,
    source: Source,
    /// Another row names the same file.
    is_shared: bool,
    is_told: bool,
    readiness: Option<Readiness>,
}

impl Shown {
    /// What a file proves, by itself or its day.
    fn placed(placement: &Placement, release: &Release) -> Shown {
        let dated = Shown::dated(Proof::Path(placement.path.clone()), release, placement.written);
        let shown = match placement.told.clone() {
            Some(launcher::Told { standing, version, is_listed }) => {
                Shown { rank: Rank::Read, standing, version, is_told: is_listed, ..dated }
            }
            None => dated,
        };
        Shown { is_shared: placement.is_shared, ..shown }
    }

    fn dated(proof: Proof, release: &Release, written: Option<u64>) -> Shown {
        Shown {
            proof,
            rank: Rank::Dated,
            standing: standing::file_standing(Some(release), written),
            version: None,
            source: Source::File,
            is_shared: false,
            is_told: false,
            readiness: None,
        }
    }

    fn title(family: &Family, release: &Release) -> Shown {
        let is_from_file = family.file_version.is_some();
        Shown {
            proof: Proof::Title(family.id),
            rank: Rank::Title,
            standing: rows::family_standing(Some(release), family),
            version: title_type::told_version(family, Some(release)).map(|version| version.to_string()),
            source: if is_from_file { Source::File } else { Source::Title },
            is_shared: false,
            is_told: if is_from_file {
                standing::has_number(release)
            } else {
                standing::is_told(release, family.id, rows::installed(family))
            },
            readiness: family.readiness,
        }
    }

    fn firm(firm: &Firm, release: &Release) -> Shown {
        let version = firm.version().map(|version| version.to_string());
        Shown {
            proof: firm.file().map_or(Proof::Running, |file| Proof::Scanned(file.path.clone())),
            rank: if version.is_some() { Rank::Read } else { Rank::Dated },
            standing: firm::standing(Some(release), firm),
            is_told: version.is_some() && standing::has_number(release),
            version,
            source: Source::File,
            is_shared: false,
            readiness: None,
        }
    }

    /// What `row` tells if `proof` names that copy.
    fn copy(row: &Row, proof: &Proof, release: &Release) -> Option<Shown> {
        match (row, proof) {
            (Row::Title { family, .. }, Proof::Title(id)) => (family.id == *id).then(|| Shown::title(family, release)),
            (Row::File { file, .. }, Proof::Scanned(path) | Proof::Path(path)) => {
                paths::is_same(&file.path, path).then(|| scanned(file, release))
            }
            (Row::Firm { firm, .. }, Proof::Scanned(path) | Proof::Path(path)) => {
                // The Luma3DS that runs came from this file.
                let own = firm.file().map_or(known::BOOT_FIRM, |file| &file.path);
                paths::is_same(own, path).then(|| Shown::firm(firm, release))
            }
            _ => None,
        }
    }
}

/// An app of the table found on the console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// Its place in the table.
    pub release: usize,
    /// The copy that tells comes first.
    pub proofs: Vec<Proof>,
    /// From the best proofs; any outdated one counts.
    pub standing: Standing,
    /// Of a copy which so stands; a day tells none.
    pub version: Option<String>,
    /// What tells the version, or that there is none.
    pub source: Source,
    /// What tells the standing.
    pub judge: Source,
    /// Other rows name all its proofs: they prove no app.
    pub is_shared: bool,
    /// Its number or hash tells how it stands, no day.
    pub is_told: bool,
    /// Whether it can start; none unless a DS-type app.
    pub readiness: Option<Readiness>,
}

impl Installed {
    /// The copy that tells, as a place to name.
    pub fn place(&self) -> Option<&Proof> {
        // The Luma3DS that runs came from this file.
        let is_boot = |proof: &&Proof| matches!(proof, Proof::Path(path) if paths::is_same(path, known::BOOT_FIRM));
        match self.proofs.first()? {
            Proof::Running => self.proofs.iter().find(is_boot),
            proof => Some(proof),
        }
    }
}

/// A path a row names, found on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Placement {
    release: usize,
    path: String,
    /// Seconds since 1970, when the card tells.
    written: Option<u64>,
    is_shared: bool,
    /// What the file itself says of its app.
    told: Option<launcher::Told>,
}

/// The table's paths found that no Titles scan reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed(Vec<Placement>);

impl Placed {
    /// Looks for each path the signed table's `releases` name.
    pub fn read(
        fs: &dyn Fs,
        releases: &[Release],
        shared: &Shared,
        launcher: Option<&Launcher>,
        job: &Transfer,
    ) -> Placed {
        // Some of its rows name a folder of their own.
        let look = |path: &str| fs.stat(path).ok().map(|entry| entry.mtime);
        let mut placed = Placed::look(releases, shared, usize::MAX, job, look);
        if let Some(launcher) = launcher {
            placed.give_launcher(launcher, releases);
        }
        placed
    }

    /// Leaves the launcher's file to the app it is.
    fn give_launcher(&mut self, launcher: &Launcher, releases: &[Release]) {
        let Some(own) = launcher.release(releases) else { return };
        let is_launcher = |placement: &Placement| launcher::is_launcher(&placement.path);
        self.0.retain(|placement| placement.release == own || !is_launcher(placement));
        for placement in self.0.iter_mut().filter(|placement| is_launcher(placement)) {
            placement.told = Some(launcher.told(&releases[own]));
            placement.is_shared = false;
        }
    }

    /// As `read` for an added store, whose word proves less.
    pub fn read_added(fs: &dyn Fs, releases: &[Release], job: &Transfer) -> Placed {
        // It may name a folder that every card has.
        let written = |path: &str| fs.stat(path).ok().filter(|entry| !entry.is_folder).map(|entry| entry.mtime);
        Placed::look(releases, &Shared::default(), MOST_ADDED, job, written)
    }

    /// The files found, each with the release that names it.
    pub fn files(&self) -> impl Iterator<Item = (usize, &str)> {
        self.0.iter().map(|placement| (placement.release, placement.path.as_str()))
    }

    /// Asks `written` once a path, until `job` is cancelled.
    fn look(
        releases: &[Release],
        shared: &Shared,
        most: usize,
        job: &Transfer,
        written: impl Fn(&str) -> Option<Option<u64>>,
    ) -> Placed {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut results: Vec<Option<Option<u64>>> = Vec::new();
        let (mut out, mut checked) = (Vec::new(), 0);
        for (release, row) in releases.iter().enumerate() {
            for file in &row.files {
                let Some(path) = words::card_path(file) else { continue };
                if is_scanned(&path) {
                    continue;
                }
                if checked >= most || job.is_cancelled() {
                    return Placed(out);
                }
                checked += 1;
                let folded = paths::fold(&path);
                let is_shared = shared.paths.contains(&folded);
                let slot = *seen.entry(folded).or_insert_with(|| {
                    let slot = results.len();
                    results.push(written(&path));
                    slot
                });
                if let Some(written) = results[slot] {
                    out.push(Placement { release, path, written, is_shared, told: None });
                }
            }
        }
        Placed(out)
    }
}

/// The table `rows` got their news from, or another.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    Own,
    Other,
}

/// What the scans showed, beside a store's apps.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub placed: &'a Placed,
    pub rows: &'a [Row],
    pub releases: &'a [Release],
}

impl Look<'_> {
    /// The app at `at` as `proof`'s copy alone shows it.
    pub(crate) fn alone(&self, at: usize, proof: &Proof) -> Option<Installed> {
        let release = &self.releases[at];
        let is_it = |own: &&Placement| {
            own.release == at && matches!(proof, Proof::Path(path) if paths::is_same(&own.path, path))
        };
        let placed = self.placed.0.iter().filter(is_it).map(|own| Shown::placed(own, release));
        let shown = self.rows.iter().filter_map(|row| Shown::copy(row, proof, release)).chain(placed);
        installed(at, release, shown.collect())
    }
}

/// The apps of `releases` shown by free proofs.
pub fn found(
    placed: &Placed,
    rows: &[Row],
    releases: &[Release],
    shared: &Shared,
    is_free: &dyn Fn(usize, &Proof) -> bool,
) -> Vec<Installed> {
    let rows: Vec<(&Row, bool)> = rows.iter().map(|row| (row, shared.has(row))).collect();
    each(placed, &rows, releases, Table::Own, is_free)
}

/// As `found`, for an added store.
pub fn found_added(
    placed: &Placed,
    rows: &[Row],
    releases: &[Release],
    is_free: &dyn Fn(usize, &Proof) -> bool,
) -> Vec<Installed> {
    let rows: Vec<(&Row, bool)> = rows.iter().map(|row| (row, false)).collect();
    each(placed, &rows, releases, Table::Other, is_free)
}

fn each(
    placed: &Placed,
    rows: &[(&Row, bool)],
    releases: &[Release],
    table: Table,
    is_free: &dyn Fn(usize, &Proof) -> bool,
) -> Vec<Installed> {
    // Both run through the releases in one order.
    let mut placements = placed.0.iter().peekable();
    let each = releases.iter().enumerate().filter_map(|(at, release)| {
        // A row's news counts places in its own table.
        let own = (table == Table::Own).then_some(at);
        let shown = |(row, is_shared): &(&Row, bool)| {
            from_row(row, own, release).map(|shown| Shown { is_shared: *is_shared, ..shown })
        };
        let mut proofs: Vec<Shown> = rows.iter().filter_map(shown).collect();
        while let Some(placement) = placements.next_if(|placement| placement.release == at) {
            if !is_shown(&placement.path, &proofs) {
                proofs.push(Shown::placed(placement, release));
            }
        }
        proofs.retain(|shown| is_free(at, &shown.proof));
        installed(at, release, proofs)
    });
    each.collect()
}

/// What `row` proves of `release`, `own` in the rows' table.
fn from_row(row: &Row, own: Option<usize>, release: &Release) -> Option<Shown> {
    let is_its = |news: &News| own.is_some() && news.release == own;
    match row {
        // Two apps may share a file's name, or an ID.
        Row::Title { family, news } => {
            let is_listed = || row.section() == Section::Homebrew && standing::lists_title(release, family.id);
            // In its own table its row names the one app.
            let is_shown = if own.is_some() { is_its(news) } else { is_listed() };
            is_shown.then(|| Shown::title(family, release))
        }
        Row::File { file, news } => {
            let is_listed = is_its(news) || homebrew::lists_file(release, file.file_name());
            is_listed.then(|| scanned(file, release))
        }
        Row::Firm { firm, news } if is_its(news) => Some(Shown::firm(firm, release)),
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

/// Whether `proof` is a program, not an extra's file.
pub fn shows_program(proof: &Proof) -> bool {
    match proof {
        Proof::Title(_) | Proof::Running => true,
        Proof::Scanned(path) | Proof::Path(path) => homebrew::is_program(path),
    }
}

/// Whether only the files of a DS-type app are here.
pub(crate) fn without_title<'a>(release: &Release, mut proofs: impl Iterator<Item = &'a Proof>) -> Option<Readiness> {
    // Other apps with a title also come as a file.
    let has_title = release.ids.iter().any(|id| Kind::of(*id) == Kind::DsiWare);
    (has_title && !proofs.any(shows_program)).then_some(Readiness::NoTitle)
}

/// The release at `release`, when any proof shows it.
fn installed(at: usize, release: &Release, mut proofs: Vec<Shown>) -> Option<Installed> {
    let is_shared = proofs.iter().all(|shown| shown.is_shared);
    proofs.retain(|shown| shown.is_shared == is_shared);
    let best = proofs.iter().map(|shown| shown.rank).min()?;
    let deciding = proofs.iter().filter(|shown| shown.rank == best);
    let standing = deciding.map(|shown| shown.standing).fold(Standing::Unknown, worse);
    let is_judging = |shown: &Shown| shown.rank == best && shown.standing == standing;
    let is_told = proofs.iter().filter(|shown| is_judging(shown)).all(|shown| shown.is_told);
    let tells = |shown: &Shown| is_judging(shown) && shown.version.is_some();
    let telling = proofs.iter().position(tells).or_else(|| proofs.iter().position(is_judging))?;
    // The copy that tells leads the others.
    proofs[..=telling].rotate_right(1);
    let Shown { version, source, .. } = proofs.first()?;
    let (version, source) = (version.clone(), *source);
    let told = proofs.iter().find_map(|shown| shown.readiness);
    let proofs: Vec<Proof> = proofs.into_iter().map(|shown| shown.proof).collect();
    let readiness = told.or_else(|| without_title(release, proofs.iter()));
    Some(Installed { release: at, proofs, standing, version, source, judge: source, is_shared, is_told, readiness })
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
