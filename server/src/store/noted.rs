//! The table's apps as the Store's note proves them.

use super::note::{self, Noted, Offered, Origin};
use super::words;
use crate::homebrew::Release;
use crate::homebrew::standing::Standing;
use crate::paths;
use crate::platform::Fs;
use crate::titles::Family;
pub use crate::titles::found::shows_program;
use crate::titles::found::{self as found_apps, Installed, Proof};
use crate::titles::launcher;
use crate::titles::rows::{self, Row};

/// A run, and what of it may still be there.
#[derive(Clone, Debug)]
struct Run {
    version: String,
    offered: Offered,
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

/// An app that its note tells of.
pub(super) struct Told {
    pub release: usize,
    /// The store's version is older than what is here.
    pub is_ahead: bool,
}

/// Apps found on the console, as their notes tell them.
pub(super) struct Corrected {
    pub found: Vec<Installed>,
    /// Those a note tells of, in the store's order.
    pub told: Vec<Told>,
}

/// `found` corrected by `origin`'s notes, whatever its store.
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
        let at = found.binary_search_by_key(&release, |app| app.release);
        // The program was not placed by the note's runs.
        if !run.has_program && at.is_ok_and(|at| found[at].proofs.iter().any(shows_program)) {
            continue;
        }
        // The listed file is the newest, whatever the note's version.
        let is_launcher = matches!(&proof, Proof::Path(path) if launcher::is_launcher(path));
        if is_launcher && at.is_ok_and(|at| found[at].is_listed) {
            continue;
        }
        // Updated by other means, a title tells for itself.
        let is_current = |id: u64| {
            let standing = |family| rows::family_standing(releases.get(release), family);
            family(rows, id).is_some_and(|family| standing(family) == Standing::Current)
        };
        let is_outdated = run.offered == Offered::Newer;
        if at.is_ok() && is_outdated && matches!(proof, Proof::Title(id) if is_current(id)) {
            continue;
        }
        told.push(Told { release, is_ahead: run.offered == Offered::Older });
        let standing = if is_outdated { Standing::Outdated } else { Standing::Current };
        let version = Some(run.version.clone()).filter(|version| !version.is_empty());
        let readiness = match proof {
            Proof::Title(id) => family(rows, id).and_then(|family| family.readiness),
            Proof::Running | Proof::Scanned(_) | Proof::Path(_) => {
                let all = at.map_or(&[][..], |at| &found[at].proofs);
                found_apps::without_title(&releases[release], all.iter().chain([&proof]))
            }
        };
        let proofs = vec![proof];
        let noted = Installed { release, proofs, standing, version, is_shared: false, is_listed: false, readiness };
        match at {
            Ok(at) => found[at] = joined(noted, std::mem::take(&mut found[at].proofs)),
            Err(at) => found.insert(at, noted),
        }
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

    /// `found` corrected, and the places ahead of the table.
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

/// `noted` with the other `proofs` of its app.
#[optimize(size)]
fn joined(mut noted: Installed, mut proofs: Vec<Proof>) -> Installed {
    let is_same = |one: &Proof, other: &Proof| match (one, other) {
        (Proof::Scanned(one) | Proof::Path(one), Proof::Scanned(other) | Proof::Path(other)) => {
            paths::is_same(one, other)
        }
        _ => one == other,
    };
    match proofs.iter().position(|proof| is_same(proof, &noted.proofs[0])) {
        Some(at) => proofs.swap(0, at),
        None => proofs.insert(0, noted.proofs.remove(0)),
    }
    noted.proofs = proofs;
    noted
}

#[cfg(test)]
mod tests;
