//! Which apps of an added store are on the console.

use std::collections::{HashMap, HashSet};

use super::Sources;
use super::identity::StoreId;
use crate::homebrew::standing::{lists_title, unique_id};
use crate::homebrew::{Release, words};
use crate::platform::Fs;
use crate::state::Transfer;
use crate::store::note::{self, Noted, Origin, folded};
use crate::store::noted::titles::{Times, Titles};
use crate::store::noted::{Corrected, NotedApps, corrected};
use crate::store::place;
use crate::store::script::Plan;
use crate::store::unistore::Catalogue;
use crate::store::words::{drawn, named};
use crate::title_id;
use crate::titles::found::{Installed, Look, Placed, Proof, found_added};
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
    /// The homebrew and noted among them, and the `.3dsx` files.
    rows: Vec<Row>,
    /// Read once for every store, before any later run.
    times: Times,
}

/// What of `row` tells an app's standing.
fn told(row: &Row) -> (Option<RowId>, Option<Version>, Option<u64>) {
    let (version, on) = match row {
        Row::Title { family, .. } => (installed_version(family), family.installed),
        Row::File { file, .. } => (None, file.written),
        _ => (None, None),
    };
    (row.id(), version, on)
}

impl PartialEq for Here {
    /// Alike when every app stands the same by both.
    fn eq(&self, other: &Here) -> bool {
        let is_alike = self.titles == other.titles && self.times == other.times;
        is_alike && self.rows.iter().map(told).eq(other.rows.iter().map(told))
    }
}

impl Here {
    /// What `rows` tell beside `noted`.
    #[optimize(size)]
    pub fn of(rows: &[Row], noted: &NotedApps) -> Here {
        let id = |row: &Row| if let Row::Title { family, .. } = row { Some(family.id) } else { None };
        let is_homebrew = |row: &Row| row.section() == Section::Homebrew;
        let is_told = |row: &&Row| match row {
            Row::Title { family, .. } => is_homebrew(row) || noted.has_added(family.id),
            Row::File { .. } => is_homebrew(row),
            Row::Firm { .. } | Row::Rom { .. } | Row::Section { .. } => false,
        };
        Here {
            titles: rows.iter().filter_map(id).collect(),
            rows: rows.iter().filter(is_told).cloned().collect(),
            times: noted.times().clone(),
        }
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
#[optimize(size)]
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

/// Files here that `apps` name, folded, app by app.
#[optimize(size)]
fn there(placed: &Placed, rows: &[Row], apps: &[Release]) -> Vec<(usize, String)> {
    let mut scanned = HashSet::new();
    for row in rows {
        if let Row::File { file, .. } = row {
            scanned.insert(folded(&file.path));
        }
    }
    let mut files: Vec<(usize, String)> = Vec::new();
    for (row, path) in placed.files() {
        files.push((row, folded(path)));
    }
    for (row, app) in apps.iter().enumerate() {
        for path in paths(app) {
            if scanned.contains(&path) {
                files.push((row, path));
            }
        }
    }
    files.sort_unstable();
    files.dedup();
    files
}

/// Whether an added store's script may place `path`.
fn is_open(path: &str) -> bool {
    place::file(path).is_ok() && place::refusal(path, false).is_none()
}

/// The scripts this console runs of the app in `row`.
fn plans(sources: &Sources, store: StoreId, catalogue: &Catalogue, row: usize) -> Vec<Plan> {
    let has_scripts = catalogue.marks.get(row).is_some_and(|mark| mark.scripts > 0);
    let opened = has_scripts.then(|| sources.open(store, catalogue, row).ok()).flatten();
    opened
        .map_or_default(|opened| opened.app.details.scripts.into_iter().filter_map(|script| script.plan.ok()).collect())
}

/// Marker for a path placed by more than one app.
const SHARED_PLACER: usize = usize::MAX;

/// Files that scripts place, each with its app's row.
#[derive(Default)]
struct Placers(HashMap<String, usize>);

impl Placers {
    /// Reads the scripts of each app naming `files`.
    fn read(files: &[(usize, String)], job: &Transfer, plans: impl Fn(usize) -> Vec<Plan>) -> Placers {
        let mut placers = HashMap::new();
        for named in files.chunk_by(|(one, _), (other, _)| one == other) {
            let row = named[0].0;
            let plans = if job.is_cancelled() { Vec::new() } else { plans(row) };
            for (_, path) in named.iter().filter(|(_, path)| plans.iter().any(|plan| plan.places(path))) {
                // A file that several place shows none of them.
                let placer = placers.entry(path.clone()).or_insert(row);
                if *placer != row {
                    *placer = SHARED_PLACER;
                }
            }
        }
        Placers(placers)
    }

    fn is_of(&self, row: usize, path: &str) -> bool {
        row != SHARED_PLACER && self.0.get(&folded(path)) == Some(&row)
    }
}

/// What may prove a store's apps, their scripts aside.
struct Evidence<'a> {
    console: &'a Console<'a>,
    origin: Origin,
    apps: &'a [Release],
    names: HashSet<&'a str>,
    claimed: Vec<Option<Claimed>>,
    titles: Titles<'a>,
}

impl Evidence<'_> {
    /// The app of `run` by its place in its store.
    fn place(&self, run: &note::Installed) -> Option<(&[Release], usize)> {
        let apps = if run.origin.is_signed() { self.console.signed } else { self.apps };
        let is_known = run.origin.is_signed() || run.origin == self.origin;
        let at = is_known.then(|| apps.iter().position(|app| named(&app.name) == run.app)).flatten();
        at.map(|at| (apps, at))
    }

    /// Whether `run` holds what `proof` shows.
    fn holds(&self, run: &note::Installed, proof: &Proof) -> bool {
        match proof {
            Proof::Title(id) => {
                let is_signed = run.origin.is_signed();
                run.mark(*id).is_some_and(|mark| !self.titles.is_lost(*id, (mark, is_signed), self.place(run)))
            }
            Proof::Scanned(path) | Proof::Path(path) => {
                run.placed.owns(self.console.fs, path) || run.placed.counts(path)
            }
            Proof::Running => false,
        }
    }

    /// Whether a run of `row`'s app that ended holds it.
    fn is_noted(&self, row: usize, proof: &Proof) -> bool {
        let mut runs = self.console.notes.installed.iter().filter(|run| run.is_of(&self.origin, &self.apps[row].name));
        runs.any(|run| self.holds(run, proof))
    }

    /// Whether only `row`'s app may be shown by it.
    fn is_free(&self, row: usize, proof: &Proof) -> bool {
        let is_own = |run: &note::Installed| run.origin == self.origin;
        // What another app's note holds is that app's alone.
        let is_anothers = |run: &&note::Installed| {
            !is_own(run) || (run.app != self.apps[row].name && self.names.contains(run.app.as_str()))
        };
        if self.console.notes.all().filter(is_anothers).any(|run| self.holds(run, proof)) {
            return false;
        }
        // What the signed table names is its app's alone.
        self.is_noted(row, proof) || (self.claimed[row].is_none() && !self.is_partial(proof))
    }

    /// Whether a stopped run put it there: no app yet.
    fn is_partial(&self, proof: &Proof) -> bool {
        let (Proof::Scanned(path) | Proof::Path(path)) = proof else { return false };
        let mut stopped = self.console.notes.unfinished.iter().filter(|run| run.origin == self.origin);
        stopped.any(|run| run.placed.is_new(path) && run.placed.owns(self.console.fs, path))
    }
}

/// The store's installed apps, by note, then by scan.
pub fn owned(
    sources: &Sources,
    store: StoreId,
    catalogue: &Catalogue,
    console: &Console<'_>,
    job: &Transfer,
) -> Vec<Owned> {
    let (apps, rows, origin) = (&catalogue.releases.releases, &console.here.rows, store.origin());
    let names = apps.iter().map(|app| app.name.as_str()).collect();
    // An app just updated has a newer title.
    let runs = console.notes.installed.iter().filter(|run| run.origin == origin);
    let times = console.here.times.renewed(console.fs, rows, runs);
    let titles = Titles { rows, signed: console.signed, times: &times };
    let claimed = claimed(console.signed, apps);
    let evidence = Evidence { console, origin: origin.clone(), apps, names, claimed, titles };
    let placed = Placed::read_added(console.fs, apps, job);
    let mut files = there(&placed, rows, apps);
    files.retain(|(row, path)| {
        let proof = Proof::Path(path.clone());
        is_open(path) && evidence.is_free(*row, &proof) && !evidence.is_noted(*row, &proof)
    });
    // A name alone proves nothing: a script must agree.
    let placers = Placers::read(&files, job, |row| plans(sources, store, catalogue, row));
    let may_prove = |row: usize, proof: &Proof| {
        let is_placed = match proof {
            Proof::Scanned(path) | Proof::Path(path) => is_open(path) && placers.is_of(row, path),
            // A title that several list shows none of them.
            Proof::Title(id) => !apps.iter().enumerate().any(|(other, app)| other != row && lists_title(app, *id)),
            Proof::Running => true,
        };
        evidence.is_free(row, proof) && (is_placed || evidence.is_noted(row, proof))
    };
    let look = Look { placed: &placed, rows, releases: apps };
    let found = found_added(&placed, rows, apps, &may_prove);
    let has_title = |id| console.here.titles.contains(&id);
    let Corrected { found, told } =
        corrected(console.fs, (console.notes, &origin), found, &look, (&titles, &has_title));
    let each = found.into_iter().map(|found| {
        let told = told.iter().find(|app| app.release == found.release);
        Owned { found, is_noted: told.is_some(), is_ahead: told.is_some_and(|app| app.is_ahead) }
    });
    each.collect()
}
