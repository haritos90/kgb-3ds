//! Which apps of an added store are on the console.

use std::collections::{HashMap, HashSet};

use super::identity::StoreId;
use crate::homebrew::standing::{Standing, unique_id};
use crate::homebrew::{Release, words};
use crate::platform::Fs;
use crate::state::Transfer;
use crate::store::note::{Installed, Noted, Offered, folded};
use crate::store::unistore::Catalogue;
use crate::store::words::drawn;
use crate::title_id;
use crate::titles::found::{Placed, Proof, found_added};
use crate::titles::rows::Row;

/// What makes an app pass for another, or touch it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    Name,
    /// A title ID both list.
    Title,
    /// A file both place.
    File,
}

/// The signed app that a store's app would pass for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claimed {
    /// The signed app's place in its table.
    pub signed: usize,
    pub by: Clash,
}

/// How a store's app stands on this console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owned {
    /// The app's place in the store's catalogue.
    pub row: usize,
    pub standing: Standing,
    pub version: Option<String>,
    /// Whether KGB installed it from this very store.
    pub is_noted: bool,
    /// Whether the store's version is older than what is here.
    pub is_ahead: bool,
}

/// What the scans of the console told.
#[derive(Clone, Copy)]
pub struct Console<'a> {
    pub fs: &'a dyn Fs,
    /// The Titles rows, as the signed table made them.
    pub rows: &'a [Row],
    pub notes: &'a Noted,
    /// The signed table's apps.
    pub signed: &'a [Release],
}

/// `id` as both kinds of listing would name one title.
pub(super) fn plain_id(id: u64) -> u64 {
    match u32::try_from(id) {
        Ok(id) => unique_id(u64::from(id) << 8).into(),
        Err(_) if title_id::is_dsiware(id) => id,
        Err(_) => unique_id(id).into(),
    }
}

fn paths(release: &Release) -> impl Iterator<Item = String> {
    release.files.iter().filter_map(|file| words::card_path(file)).map(|path| folded(&path))
}

/// The signed app each of `apps` would pass for.
pub fn claimed(signed: &[Release], apps: &[Release]) -> Vec<Option<Claimed>> {
    let (mut names, mut titles, mut files) = (HashMap::new(), HashMap::new(), HashMap::new());
    for (at, release) in signed.iter().enumerate() {
        names.entry(drawn(&release.name)).or_insert(at);
        for id in &release.ids {
            titles.entry(plain_id(*id)).or_insert(at);
        }
        for path in paths(release) {
            files.entry(path).or_insert(at);
        }
    }
    let of = |app: &Release| {
        let by = |by: Clash| move |signed: &usize| Claimed { signed: *signed, by };
        let title = || app.ids.iter().find_map(|id| titles.get(&plain_id(*id)));
        let file = || paths(app).find_map(|path| files.get(&path).copied());
        names
            .get(&drawn(&app.name))
            .map(by(Clash::Name))
            .or_else(|| title().map(by(Clash::Title)))
            .or_else(|| file().as_ref().map(by(Clash::File)))
    };
    apps.iter().map(of).collect()
}

/// Whether something a run placed is still there.
fn is_there(console: &Console<'_>, titles: &HashSet<u64>, run: &Installed) -> bool {
    run.placed.titles().iter().any(|title| titles.contains(title))
        || run.placed.files().any(|file| run.placed.owns(console.fs, &file.path))
}

/// The store's installed apps, by note, then by scan.
pub fn owned(store: StoreId, catalogue: &Catalogue, console: &Console<'_>, job: &Transfer) -> Vec<Owned> {
    let apps = &catalogue.releases.releases;
    let titles: HashSet<u64> = console
        .rows
        .iter()
        .filter_map(|row| if let Row::Title { family, .. } = row { Some(family.id) } else { None })
        .collect();
    let origin = store.origin();
    let own = console.notes.installed.iter().filter(|run| run.origin == origin && is_there(console, &titles, run));
    // The newest run that is still there speaks.
    let mut runs: HashMap<&str, &Installed> = HashMap::new();
    for run in own {
        runs.entry(&run.app).or_insert(run);
    }
    // What another store's note holds is its app's alone.
    let others: Vec<&Installed> = console.notes.all().filter(|run| run.origin != origin).collect();
    let is_free = |proof: &Proof| {
        !others.iter().any(|run| match proof {
            Proof::Title(id) => run.placed.titles().contains(id),
            Proof::Scanned(path) | Proof::Path(path) => run.placed.owns(console.fs, path) || run.placed.counts(path),
            Proof::Running => false,
        })
    };
    let placed = Placed::read_added(console.fs, apps, job);
    let mut found = found_added(&placed, console.rows, apps, &is_free).into_iter().peekable();
    let claimed = claimed(console.signed, apps);
    let each = apps.iter().zip(claimed).enumerate().filter_map(|(row, (app, claimed))| {
        let scanned = found.next_if(|found| found.release == row);
        if let Some(run) = runs.get(app.name.as_str()) {
            let is_back = run.placed.proof(console.fs).is_some_and(|(_, is_back)| is_back);
            let version = Some(run.version.clone()).filter(|version| !is_back && !version.is_empty());
            let offered = if is_back { Offered::Newer } else { run.offered(&app.version, &app.released) };
            let standing = if offered == Offered::Newer { Standing::Outdated } else { Standing::Current };
            return Some(Owned { row, standing, version, is_noted: true, is_ahead: offered == Offered::Older });
        }
        // What the signed table names is its app's alone.
        let scanned = scanned.filter(|_| claimed.is_none())?;
        Some(Owned { row, standing: scanned.standing, version: scanned.version, is_noted: false, is_ahead: false })
    });
    each.collect()
}
