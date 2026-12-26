//! The table's apps as the Store's note proves them.

use super::note::{self, Noted, Offered, Origin};
use super::words;
use crate::homebrew::Release;
use crate::homebrew::standing::{self, Standing};
use crate::paths;
use crate::platform::Fs;
use crate::time::DAY_SECONDS;
use crate::titles::Family;
pub use crate::titles::found::shows_program;
use crate::titles::found::{self as found_apps, Installed, Proof, Source};
use crate::titles::rows::Row;
use crate::version::Version;

/// A run, and what of it may still be there.
#[derive(Clone, Debug)]
struct Run {
    version: String,
    offered: Offered,
    /// Seconds since 1970, as it began.
    when: u64,
    titles: Vec<u64>,
    /// A file that shows it is on the card.
    path: Option<String>,
    has_program: bool,
}

/// An app of the table; its oldest version comes first.
#[derive(Clone, Debug)]
struct NotedApp {
    release: usize,
    runs: Vec<Run>,
}

/// What the note says of the table's apps.
#[derive(Clone, Debug, Default)]
pub struct NotedApps {
    /// In the table's order.
    apps: Vec<NotedApp>,
    /// The runs of added stores.
    others: Noted,
}

/// The installed title `id` among `rows`.
fn family(rows: &[Row], id: u64) -> Option<&Family> {
    rows.iter().find_map(|row| match row {
        Row::Title { family, .. } if family.id == id => Some(&**family),
        _ => None,
    })
}

impl NotedApp {
    /// The apps of `releases` that `noted` has from `origin`.
    #[optimize(size)]
    fn all(fs: &dyn Fs, noted: &Noted, origin: &Origin, releases: &[Release]) -> Vec<NotedApp> {
        let of = |run: &note::Installed, release: &Release| {
            let proof = run.placed.proof(fs);
            let own = Run {
                version: run.version.clone(),
                offered: run.offered(&release.version, &release.released),
                when: run.when,
                titles: run.placed.titles().to_vec(),
                path: proof.map(|(file, _)| file.path.clone()),
                has_program: run.placed.has_program(),
            };
            // The version before its last update has no name here.
            let is_back = proof.is_some_and(|(_, is_back)| is_back);
            if is_back { Run { version: String::new(), offered: Offered::Newer, ..own } } else { own }
        };
        let apps = releases.iter().enumerate().filter_map(|(at, release)| {
            let runs = noted.speakers(origin, &words::named(&release.name));
            let runs: Vec<Run> = runs.into_iter().map(|run| of(run, release)).collect();
            (!runs.is_empty()).then_some(NotedApp { release: at, runs })
        });
        apps.collect()
    }

    /// Its oldest run still there, and what shows it.
    fn here(&self, has_title: &dyn Fn(u64) -> bool) -> Option<(&Run, Proof)> {
        self.runs.iter().find_map(|run| {
            let title = run.titles.iter().find(|title| has_title(**title));
            let path = || run.path.clone().map(Proof::Path);
            Some((run, title.map(|title| Proof::Title(*title)).or_else(path)?))
        })
    }
}

impl Run {
    /// How its app stands by the note alone.
    fn standing(&self) -> Standing {
        if self.offered == Offered::Newer { Standing::Outdated } else { Standing::Current }
    }

    /// Whether it installed the title that dates from `on`.
    fn installed(&self, on: Option<u64>) -> bool {
        // No run lasts a day: beyond, it is another copy.
        on.is_none_or(|on| on.abs_diff(self.when) <= DAY_SECONDS)
    }

    /// Whether `version` is the one it installed.
    fn is_of(&self, version: &str) -> bool {
        version == self.version || Version::parse(version).is_some_and(|own| standing::is_named(&self.version, own))
    }

    /// Whether the note tells more than what was `read`.
    fn tells_beyond(&self, read: &Installed) -> bool {
        let is_alike = read.standing == self.standing();
        let Some(version) = &read.version else { return is_alike || !read.is_told };
        // The FIRM it placed runs from the next start on.
        if read.proofs.contains(&Proof::Running) {
            return Version::parse(&self.version) > Version::parse(version);
        }
        let is_agreed = is_alike && self.is_of(version);
        !(read.is_told || is_agreed)
    }

    /// The app of `release` as the note alone tells it.
    fn recorded(&self, at: usize, proofs: Vec<Proof>, title: Option<&Family>, release: &Release) -> Installed {
        let readiness = match proofs.first() {
            Some(Proof::Title(_)) => title.and_then(|title| title.readiness),
            _ => found_apps::without_title(release, proofs.iter()),
        };
        Installed {
            release: at,
            proofs,
            standing: self.standing(),
            version: Some(self.version.clone()).filter(|version| !version.is_empty()),
            source: Source::Record,
            is_shared: false,
            is_told: false,
            readiness,
        }
    }
}

/// An app that its note tells of.
pub(super) struct Told {
    pub release: usize,
    /// The store's version is older than what is here.
    pub is_ahead: bool,
}

/// Apps on the console, noted where nothing is read.
pub(super) struct Corrected {
    pub found: Vec<Installed>,
    /// Those a note tells of, in the store's order.
    pub told: Vec<Told>,
}

/// `found`, and what `origin`'s notes alone tell, whatever its store.
pub(super) fn corrected(
    fs: &dyn Fs,
    (noted, origin): (&Noted, &Origin),
    found: Vec<Installed>,
    rows: &[Row],
    has_title: &dyn Fn(u64) -> bool,
    releases: &[Release],
) -> Corrected {
    correct(&NotedApp::all(fs, noted, origin, releases), found, rows, has_title, releases)
}

#[optimize(size)]
fn correct(
    apps: &[NotedApp],
    mut found: Vec<Installed>,
    rows: &[Row],
    has_title: &dyn Fn(u64) -> bool,
    releases: &[Release],
) -> Corrected {
    let mut told = Vec::new();
    for app in apps {
        let (release, Some((run, proof))) = (app.release, app.here(has_title)) else { continue };
        let place = found.binary_search_by_key(&release, |app| app.release);
        // The program was not placed by the note's runs.
        if !run.has_program && place.is_ok_and(|at| found[at].proofs.iter().any(shows_program)) {
            continue;
        }
        let title = if let Proof::Title(id) = proof { family(rows, id) } else { None };
        let (at, read) = match place {
            Ok(at) => (at, Some(found.remove(at))),
            // The table may not name the title its script installs.
            Err(at) => (at, title.and_then(|title| found_apps::of_title(release, &releases[release], title))),
        };
        let is_own = title.is_none_or(|title| run.installed(title.installed));
        let tells = is_own && read.as_ref().is_none_or(|read| run.tells_beyond(read));
        let is_alike = read.as_ref().and_then(|read| read.version.as_ref()).is_some_and(|version| run.is_of(version));
        told.push(Told { release, is_ahead: run.offered == Offered::Older && (tells || is_alike) });
        let shown = match read {
            // Only the note tells which app a shared file is.
            Some(read) if !tells => Installed { proofs: joined(read.proofs, proof, false), is_shared: false, ..read },
            read => {
                let proofs = joined(read.map_or_default(|read| read.proofs), proof, true);
                run.recorded(release, proofs, title, &releases[release])
            }
        };
        found.insert(at, shown);
    }
    Corrected { found, told }
}

impl NotedApps {
    /// Reads the note, and looks for what it names.
    #[optimize(size)]
    pub fn read(fs: &dyn Fs, releases: &[Release]) -> NotedApps {
        let noted = Noted::seen(fs);
        let apps = NotedApp::all(fs, &noted, &Origin::Table, releases);
        let Noted { mut installed, mut unfinished } = noted;
        for runs in [&mut installed, &mut unfinished] {
            runs.retain(|run| run.origin != Origin::Table);
            // A program changed since is not that store's.
            runs.iter_mut().for_each(|run| run.placed.drop_changed_programs(fs));
        }
        NotedApps { apps, others: Noted { installed, unfinished } }
    }

    /// Whether an added store's app holds what `proof` shows.
    fn is_of_another(&self, proof: &Proof) -> bool {
        match proof {
            Proof::Title(id) => self.others.is_title_of_another(&Origin::Table, *id),
            Proof::Scanned(path) | Proof::Path(path) => self.others.is_file_of_another(&Origin::Table, path),
            Proof::Running => false,
        }
    }

    /// `found` with what notes alone tell, and those ahead.
    #[optimize(size)]
    pub fn corrected(
        &self,
        mut found: Vec<Installed>,
        rows: &[Row],
        releases: &[Release],
    ) -> (Vec<Installed>, Vec<usize>) {
        found.iter_mut().for_each(|app| app.proofs.retain(|proof| !self.is_of_another(proof)));
        found.retain(|app| !app.proofs.is_empty());
        let has_title = |id| family(rows, id).is_some();
        let Corrected { found, told } = correct(&self.apps, found, rows, &has_title, releases);
        (found, told.iter().filter(|app| app.is_ahead).map(|app| app.release).collect())
    }
}

/// `proofs` with `own` among them once, first if it `leads`.
#[optimize(size)]
fn joined(mut proofs: Vec<Proof>, own: Proof, leads: bool) -> Vec<Proof> {
    let is_own = |proof: &Proof| match (proof, &own) {
        (Proof::Scanned(one) | Proof::Path(one), Proof::Scanned(other) | Proof::Path(other)) => {
            paths::is_same(one, other)
        }
        _ => *proof == own,
    };
    match proofs.iter().position(is_own) {
        Some(at) if leads => proofs.swap(0, at),
        Some(_) => {}
        None if leads => proofs.insert(0, own),
        None => proofs.push(own),
    }
    proofs
}

#[cfg(test)]
mod tests;
