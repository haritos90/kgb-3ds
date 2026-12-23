//! Which apps of an added store are on the console.

use std::collections::{HashMap, HashSet};

use super::identity::StoreId;
use crate::homebrew::standing::unique_id;
use crate::homebrew::{Release, words};
use crate::platform::Fs;
use crate::pump::Reader;
use crate::state::Transfer;
use crate::store::note::{self, Noted, Origin, folded};
use crate::store::noted::{Corrected, corrected};
use crate::store::place;
use crate::store::script::Plan;
use crate::store::unistore::index::Stamp;
use crate::store::unistore::{App, Catalogue, MOST_ENTRY_BYTES};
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

/// Files here that `apps` name, folded, app by app.
fn there(placed: &Placed, rows: &[Row], apps: &[Release]) -> Vec<(usize, String)> {
    let path = |row: &Row| if let Row::File { file, .. } = row { Some(folded(&file.path)) } else { None };
    let scanned: HashSet<String> = rows.iter().filter_map(path).collect();
    let listed = apps.iter().enumerate().flat_map(|(row, app)| paths(app).map(move |path| (row, path)));
    let listed = listed.filter(|(_, path)| scanned.contains(path));
    let mut files: Vec<_> = placed.files().map(|(row, path)| (row, folded(path))).chain(listed).collect();
    files.sort_unstable();
    files.dedup();
    files
}

/// Whether an added store's script may place `path`.
fn is_open(path: &str) -> bool {
    place::file(path).is_ok() && place::refusal(path, false).is_none()
}

/// The entries of a store's file, read one by one.
struct Entries<'a> {
    origin: Origin,
    catalogue: &'a Catalogue,
    file: Reader,
}

impl<'a> Entries<'a> {
    /// None once the file is not the one listed.
    fn open(fs: &dyn Fs, store: StoreId, catalogue: &'a Catalogue) -> Option<Entries<'a>> {
        let path = store.file();
        let is_listed = Stamp::of(fs, &path).ok()? == Some(catalogue.stamp);
        let file = Reader { file: is_listed.then(|| fs.open(&path).ok())??, offset: 0, remaining: 0 };
        Some(Entries { origin: store.origin(), catalogue, file })
    }

    /// The scripts this console runs of `row`'s app.
    fn plans(&mut self, row: usize) -> Vec<Plan> {
        let Catalogue { releases, marks, .. } = self.catalogue;
        let mark = marks.get(row).filter(|mark| mark.scripts > 0 && mark.length <= MOST_ENTRY_BYTES);
        let Some((release, mark)) = releases.releases.get(row).zip(mark) else { return Vec::new() };
        (self.file.offset, self.file.remaining) = (mark.at, mark.length.into());
        let app = App::read(&mut self.file, &self.origin).ok().filter(|app| app.release.name == release.name);
        app.map_or_default(|app| app.details.scripts.into_iter().filter_map(|script| script.plan.ok()).collect())
    }
}

/// Files that scripts place, each with its app's row.
#[derive(Default)]
struct Placers(HashMap<String, Option<usize>>);

impl Placers {
    /// Reads the scripts of each app naming `files`.
    fn read(fs: &dyn Fs, store: StoreId, catalogue: &Catalogue, files: &[(usize, String)], job: &Transfer) -> Placers {
        let entries = if files.is_empty() { None } else { Entries::open(fs, store, catalogue) };
        let (mut placers, Some(mut entries)) = (HashMap::new(), entries) else { return Placers::default() };
        for named in files.chunk_by(|(one, _), (other, _)| one == other) {
            let row = named[0].0;
            let plans = if job.is_cancelled() { Vec::new() } else { entries.plans(row) };
            for (_, path) in named.iter().filter(|(_, path)| plans.iter().any(|plan| plan.places(path))) {
                // A file that several place shows none of them.
                let placer = placers.entry(path.clone()).or_insert(Some(row));
                *placer = placer.filter(|other| *other == row);
            }
        }
        Placers(placers)
    }

    fn is_of(&self, row: usize, path: &str) -> bool {
        self.0.get(&folded(path)) == Some(&Some(row))
    }
}

/// What may prove a store's apps, their scripts aside.
struct Evidence<'a> {
    console: &'a Console<'a>,
    origin: Origin,
    apps: &'a [Release],
    names: HashSet<&'a str>,
    claimed: Vec<Option<Claimed>>,
}

impl Evidence<'_> {
    /// Whether `run` holds what `proof` shows.
    fn holds(&self, run: &note::Installed, proof: &Proof) -> bool {
        match proof {
            Proof::Title(id) => run.placed.titles().contains(id),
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
pub fn owned(store: StoreId, catalogue: &Catalogue, console: &Console<'_>, job: &Transfer) -> Vec<Owned> {
    let (apps, rows, origin) = (&catalogue.releases.releases, &console.here.rows, store.origin());
    let names = apps.iter().map(|app| app.name.as_str()).collect();
    let evidence = Evidence { console, origin: origin.clone(), apps, names, claimed: claimed(console.signed, apps) };
    let placed = Placed::read_added(console.fs, apps, job);
    let mut files = there(&placed, rows, apps);
    files.retain(|(row, path)| {
        let proof = Proof::Path(path.clone());
        is_open(path) && evidence.is_free(*row, &proof) && !evidence.is_noted(*row, &proof)
    });
    // A name alone proves nothing: a script must agree.
    let placers = Placers::read(console.fs, store, catalogue, &files, job);
    let may_prove = |row: usize, proof: &Proof| {
        let is_placed = match proof {
            Proof::Scanned(path) | Proof::Path(path) => is_open(path) && placers.is_of(row, path),
            Proof::Title(_) | Proof::Running => true,
        };
        evidence.is_free(row, proof) && (is_placed || evidence.is_noted(row, proof))
    };
    let found = found_added(&placed, rows, apps, &may_prove);
    let has_title = |id| console.here.titles.contains(&id);
    let Corrected { found, told } = corrected(console.fs, (console.notes, &origin), found, rows, &has_title, apps);
    let each = found.into_iter().map(|found| {
        let told = told.iter().find(|app| app.release == found.release);
        Owned { found, is_noted: told.is_some(), is_ahead: told.is_some_and(|app| app.is_ahead) }
    });
    each.collect()
}
