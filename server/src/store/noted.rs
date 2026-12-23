//! The table's apps as the Store's note proves them.

use std::collections::HashMap;

use super::note::{self, Noted, Offered, Origin};
use super::{place, words};
use crate::homebrew::Release;
use crate::homebrew::standing::Standing;
use crate::paths;
use crate::platform::Fs;
use crate::titles::Family;
use crate::titles::found::{Installed, Proof};
use crate::titles::rows::{self, Row};

/// A run, and what of it may still be there.
#[derive(Clone, Debug)]
struct Run {
    version: String,
    offered: Offered,
    titles: Vec<u64>,
    /// A file of it that is on the card.
    path: Option<String>,
}

/// An app of the table; its newest run comes first.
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

impl NotedApps {
    /// Reads the note, and looks for what it names.
    pub fn read(fs: &dyn Fs, releases: &[Release]) -> NotedApps {
        let noted = Noted::seen(fs);
        let mut runs: HashMap<&str, Vec<&note::Installed>> = HashMap::new();
        for run in noted.installed.iter().filter(|run| run.origin == Origin::Table) {
            runs.entry(&run.app).or_default().push(run);
        }
        let of = |run: &note::Installed, release: &Release| Run {
            version: run.version.clone(),
            offered: run.offered(&release.version, &release.released),
            titles: run.placed.titles().to_vec(),
            path: run.placed.files().find(|file| run.placed.stands(fs, &file.path)).map(|file| file.path.clone()),
        };
        let apps = releases.iter().enumerate().filter_map(|(at, release)| {
            let runs = runs.get(words::named(&release.name).as_str())?;
            Some(NotedApp { release: at, runs: runs.iter().map(|run| of(run, release)).collect() })
        });
        let apps = apps.collect();
        let Noted { mut installed, mut unfinished } = noted;
        for runs in [&mut installed, &mut unfinished] {
            runs.retain(|run| run.origin != Origin::Table);
            // A program changed since is not that store's.
            runs.iter_mut().for_each(|run| run.placed.drop_changed(fs, place::PROGRAMS));
        }
        NotedApps { apps, others: Noted { installed, unfinished } }
    }

    /// Each app there: its place, newest run and proof.
    fn here<'a>(&'a self, rows: &'a [Row]) -> impl Iterator<Item = (usize, &'a Run, Proof)> {
        self.apps.iter().filter_map(move |app| {
            app.runs.iter().find_map(|run| {
                let title = run.titles.iter().find(|title| family(rows, **title).is_some());
                let path = || run.path.clone().map(Proof::Path);
                Some((app.release, run, title.map(|title| Proof::Title(*title)).or_else(path)?))
            })
        })
    }

    /// Places whose table version is older than what is there.
    pub fn ahead(&self, rows: &[Row]) -> Vec<usize> {
        self.here(rows).filter(|(_, run, _)| run.offered == Offered::Older).map(|(release, ..)| release).collect()
    }

    /// Whether an added store's app holds what `proof` shows.
    fn is_of_another(&self, proof: &Proof) -> bool {
        match proof {
            Proof::Title(id) => self.others.is_title_of_another(&Origin::Table, *id),
            Proof::Scanned(path) | Proof::Path(path) => self.others.is_file_of_another(&Origin::Table, path),
            Proof::Running => false,
        }
    }

    /// `found`, in the table's order, with what the note knows.
    pub fn corrected(&self, mut found: Vec<Installed>, rows: &[Row], releases: &[Release]) -> Vec<Installed> {
        found.iter_mut().for_each(|app| app.proofs.retain(|proof| !self.is_of_another(proof)));
        found.retain(|app| !app.proofs.is_empty());
        for (release, run, proof) in self.here(rows) {
            let at = found.binary_search_by_key(&release, |app| app.release);
            // Updated by other means, a title tells for itself.
            let is_current = |id: u64| {
                let standing = |family| rows::family_standing(releases.get(release), family);
                family(rows, id).is_some_and(|family| standing(family) == Standing::Current)
            };
            let is_outdated = run.offered == Offered::Newer;
            if at.is_ok() && is_outdated && matches!(proof, Proof::Title(id) if is_current(id)) {
                continue;
            }
            let standing = if is_outdated { Standing::Outdated } else { Standing::Current };
            let version = Some(run.version.clone()).filter(|version| !version.is_empty());
            let noted = Installed { release, proofs: vec![proof], standing, version, is_shared: false };
            match at {
                Ok(at) => found[at] = joined(noted, std::mem::take(&mut found[at].proofs)),
                Err(at) => found.insert(at, noted),
            }
        }
        found
    }
}

/// `noted` with the other `proofs` of its app.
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
