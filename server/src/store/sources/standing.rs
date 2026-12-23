//! Which apps of an added store are on the console.

use std::collections::{HashMap, HashSet};

use super::identity::StoreId;
use crate::homebrew::standing::{Standing, unique_id};
use crate::homebrew::{Release, words};
use crate::platform::Fs;
use crate::state::Transfer;
use crate::store::note::{self, Noted, Offered, folded};
use crate::store::noted::joined;
use crate::store::unistore::Catalogue;
use crate::store::words::drawn;
use crate::title_id;
use crate::titles::found::{Installed, Placed, Proof, found_added};
use crate::titles::rows::{Row, RowId, Section};
use crate::titles::title_type::installed_version;
use crate::version::Version;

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
    /// Its place in the store's catalogue, and what shows it.
    pub found: Installed,
    /// Whether KGB installed it from this very store.
    pub is_noted: bool,
    /// Whether the store's version is older than what is here.
    pub is_ahead: bool,
}

/// What the Titles rows tell of added stores' apps.
#[derive(Clone, Debug, Default)]
pub struct Here {
    /// Every installed title.
    titles: HashSet<u64>,
    /// The homebrew among them, and the `.3dsx` files.
    rows: Vec<Row>,
}

/// What of `row` tells an app's standing.
fn told(row: &Row) -> (Option<RowId>, Option<Version>, Option<u64>) {
    let (version, written) = match row {
        Row::Title { family, .. } => (installed_version(family), None),
        Row::File { file, .. } => (None, file.written),
        _ => (None, None),
    };
    (row.id(), version, written)
}

impl PartialEq for Here {
    /// Alike when every app stands the same by both.
    fn eq(&self, other: &Here) -> bool {
        self.titles == other.titles && self.rows.iter().map(told).eq(other.rows.iter().map(told))
    }
}

impl Here {
    pub fn of(rows: &[Row]) -> Here {
        let id = |row: &Row| if let Row::Title { family, .. } = row { Some(family.id) } else { None };
        let is_program =
            |row: &&Row| matches!(row, Row::Title { .. } | Row::File { .. }) && row.section() == Section::Homebrew;
        Here { titles: rows.iter().filter_map(id).collect(), rows: rows.iter().filter(is_program).cloned().collect() }
    }
}

/// What the scans of the console told.
#[derive(Clone, Copy)]
pub struct Console<'a> {
    pub fs: &'a dyn Fs,
    pub here: &'a Here,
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

/// What still shows a run, and whether one step back.
fn proof(console: &Console<'_>, run: &note::Installed) -> Option<(Proof, bool)> {
    let telling = run.placed.proof(console.fs);
    let title = run.placed.titles().iter().find(|title| console.here.titles.contains(title));
    let other = || run.placed.files().find(|file| run.placed.owns(console.fs, &file.path));
    let file = || telling.map(|(file, _)| file).or_else(other);
    let proof =
        title.map(|title| Proof::Title(*title)).or_else(|| file().map(|file| Proof::Path(file.path.clone())))?;
    Some((proof, telling.is_some_and(|(_, is_back)| is_back)))
}

/// The store's installed apps, by note, then by scan.
pub fn owned(store: StoreId, catalogue: &Catalogue, console: &Console<'_>, job: &Transfer) -> Vec<Owned> {
    let apps = &catalogue.releases.releases;
    let origin = store.origin();
    let Noted { installed, unfinished } = console.notes;
    // The newest run that is still there speaks.
    let mut runs: HashMap<&str, (&note::Installed, (Proof, bool))> = HashMap::new();
    for run in installed.iter().filter(|run| run.origin == origin) {
        if !runs.contains_key(run.app.as_str())
            && let Some(proof) = proof(console, run)
        {
            runs.insert(&run.app, (run, proof));
        }
    }
    // What another store's note holds is its app's alone.
    let others: Vec<&note::Installed> = console.notes.all().filter(|run| run.origin != origin).collect();
    // A stopped run's files are no app yet.
    let has_ended = |app: &str| installed.iter().any(|run| run.is_of(&origin, app));
    let stopped: Vec<&note::Installed> =
        unfinished.iter().filter(|run| run.origin == origin && !has_ended(&run.app)).collect();
    let is_free = |proof: &Proof| match proof {
        Proof::Title(id) => !others.iter().any(|run| run.placed.titles().contains(id)),
        Proof::Scanned(path) | Proof::Path(path) => {
            let is_others = |run: &&note::Installed| run.placed.owns(console.fs, path) || run.placed.counts(path);
            let is_partial = |run: &&note::Installed| run.placed.is_new(path) && run.placed.owns(console.fs, path);
            !others.iter().any(is_others) && !stopped.iter().any(is_partial)
        }
        Proof::Running => true,
    };
    let placed = Placed::read_added(console.fs, apps, job);
    let mut found = found_added(&placed, &console.here.rows, apps, &is_free).into_iter().peekable();
    let claimed = claimed(console.signed, apps);
    let each = apps.iter().zip(claimed).enumerate().filter_map(|(release, (app, claimed))| {
        let scanned = found.next_if(|found| found.release == release);
        if let Some((run, (proof, is_back))) = runs.remove(app.name.as_str()) {
            // The version before its last update has no name here.
            let version = Some(run.version.clone()).filter(|version| !is_back && !version.is_empty());
            let offered = if is_back { Offered::Newer } else { run.offered(&app.version, &app.released) };
            let standing = if offered == Offered::Newer { Standing::Outdated } else { Standing::Current };
            let noted = Installed { release, proofs: vec![proof], standing, version, is_shared: false };
            let found = joined(noted, scanned.map_or_default(|scanned| scanned.proofs));
            return Some(Owned { found, is_noted: true, is_ahead: offered == Offered::Older });
        }
        // What the signed table names is its app's alone.
        let found = scanned.filter(|_| claimed.is_none())?;
        Some(Owned { found, is_noted: false, is_ahead: false })
    });
    each.collect()
}
