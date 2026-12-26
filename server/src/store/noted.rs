//! The table's apps as the Store's note proves them.

pub(super) mod titles;

use self::titles::{Times, Titles};
use super::note::{self, Mark, Noted, Offered, Origin, Stamp, Stands, Whose, is_after};
use super::words;
use crate::homebrew::standing::{self, Standing};
use crate::homebrew::{Release, known};
use crate::paths;
use crate::platform::Fs;
pub use crate::titles::found::shows_program;
use crate::titles::found::{self as found_apps, Installed, Look, Proof, Source};
use crate::version::Version;

/// A run, and what of it may still be there.
#[derive(Clone, Debug)]
struct Run {
    version: String,
    offered: Offered,
    /// Seconds since 1970, as it began.
    when: u64,
    titles: Vec<(u64, Mark)>,
    /// A file that shows it is on the card.
    path: Option<String>,
    /// That file is back at the release before, unnamed here.
    is_back: bool,
    /// Its programs that may name their version.
    versioned: Vec<(String, Stands)>,
    has_program: bool,
    /// The file naming its version is as placed.
    has_build: bool,
}

/// A run's title that is there, and whose it is.
struct There<'a> {
    run: &'a Run,
    id: u64,
    whose: Whose,
    /// Seconds since 1970, as it was installed.
    on: Option<u64>,
}

/// The copy that speaks for an app.
struct Speaker<'a> {
    run: &'a Run,
    proof: Proof,
    says: Says,
}

/// How a copy speaks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Says {
    /// As its run left it: the note tells the rest.
    AsLeft,
    /// As a file of the release before.
    Back,
    /// As without a note.
    Read,
}

/// What a note tells in place of a reading.
#[derive(Clone, Copy)]
struct Beyond {
    version: bool,
    standing: bool,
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
    times: Times,
    is_partial: bool,
}

impl NotedApp {
    /// The apps of `releases` that `noted` has from `origin`.
    #[optimize(size)]
    fn all(fs: &dyn Fs, noted: &Noted, origin: &Origin, releases: &[Release]) -> Vec<NotedApp> {
        let of = |run: &note::Installed, release: &Release| {
            let (proof, versioned) = (run.placed.proof(fs), run.placed.versioned(fs).into_iter());
            let mut build = run.placed.there(fs, |path| paths::is_same(path, known::TWILIGHT_VERSION.0));
            Run {
                version: run.version.clone(),
                offered: run.offered(&release.version, &release.released),
                when: run.when,
                titles: run.placed.titles().filter_map(|id| Some((id, run.mark(id)?))).collect(),
                path: proof.map(|(file, _)| file.path.clone()),
                is_back: proof.is_some_and(|(_, is_back)| is_back),
                versioned: versioned.map(|(file, stands)| (file.path.clone(), stands)).collect(),
                has_program: run.placed.has_program(),
                has_build: build.any(|(_, stands)| stands == Stands::AsLeft),
            }
        };
        let apps = releases.iter().enumerate().filter_map(|(at, release)| {
            let runs = noted.speakers(origin, &words::named(&release.name));
            let runs: Vec<Run> = runs.into_iter().map(|run| of(run, release)).collect();
            (!runs.is_empty()).then_some(NotedApp { release: at, runs })
        });
        apps.collect()
    }

    /// The copy that speaks; a file `tells` its version.
    #[optimize(size)]
    fn here(
        &self,
        has_title: &dyn Fn(Mark, u64) -> bool,
        now: &dyn Fn(u64) -> Option<Stamp>,
        tells: &dyn Fn(&str) -> bool,
    ) -> Option<Speaker<'_>> {
        let there = |run| {
            move |(id, mark): &(u64, Mark)| {
                let now = has_title(*mark, *id).then(|| now(*id))?;
                // No row shows it: nothing says otherwise.
                let whose = now.map_or(Whose::Own, |now| mark.whose(now));
                Some(There { run, id: *id, whose, on: now.and_then(|now| now.installed) })
            }
        };
        let titles: Vec<There> = self.runs.iter().flat_map(|run| run.titles.iter().filter_map(there(run))).collect();
        let as_left = self.runs.iter().find_map(|run| {
            let title = titles.iter().find(|title| std::ptr::eq(title.run, run) && title.whose == Whose::Own);
            if let Some(title) = title {
                return Some(Speaker { run, proof: Proof::Title(title.id), says: Says::AsLeft });
            }
            let is_silent = titles.iter().any(|title| title.came_after(run));
            let (path, says) = run.file(tells).filter(|_| !is_silent)?;
            Some(Speaker { run, proof: Proof::Path(path.into()), says })
        });
        as_left.or_else(|| {
            let title = titles.iter().find(|title| title.whose == Whose::Another).or(titles.first())?;
            Some(Speaker { run: title.run, proof: Proof::Title(title.id), says: Says::Read })
        })
    }
}

impl There<'_> {
    /// Whether another copy came after what `run` placed.
    fn came_after(&self, run: &Run) -> bool {
        let is_later = |on| run.when <= self.run.when || is_after(on, run.when);
        self.whose == Whose::Another && self.on.is_none_or(is_later)
    }
}

impl Run {
    /// Its file that speaks, best one that `tells` a version.
    fn file(&self, tells: &dyn Fn(&str) -> bool) -> Option<(&str, Says)> {
        let of = |is_back| if is_back { Says::Back } else { Says::AsLeft };
        let telling = self.versioned.iter().filter(|(path, _)| tells(path)).min_by_key(|(_, stands)| *stands);
        match telling {
            // What replaced it tells its own version.
            Some((_, Stands::Changed)) => None,
            Some((path, stands)) => Some((path, of(*stands == Stands::Back))),
            None => self.path.as_deref().map(|path| (path, of(self.is_back))),
        }
    }

    /// As its file alone proves it.
    fn undone(&self) -> Run {
        Run { version: String::new(), offered: Offered::Newer, ..self.clone() }
    }

    /// How its app stands by the note alone.
    fn standing(&self) -> Standing {
        if self.offered == Offered::Newer { Standing::Outdated } else { Standing::Current }
    }

    /// Whether `version` is the one it installed.
    fn is_of(&self, version: &str) -> bool {
        version == self.version || Version::parse(version).is_some_and(|own| standing::is_named(&self.version, own))
    }

    /// Whether title `id`, read as `now`, is its own.
    fn is_own(&self, id: u64, now: Stamp) -> bool {
        self.titles.iter().any(|(title, mark)| *title == id && mark.is_of(now))
    }

    /// Whether what tells a version is just as left.
    fn is_untouched(&self, source: Source, proof: &Proof) -> bool {
        let is_exact = |(title, mark): &(u64, Mark)| *proof == Proof::Title(*title) && mark.is_exact();
        match source {
            Source::File => self.has_build || matches!(proof, Proof::Path(_)),
            Source::Title => self.titles.iter().any(is_exact),
            Source::Record => false,
        }
    }

    /// What the note tells beyond what was `read` of `proof`.
    fn beyond(&self, read: &Installed, proof: &Proof) -> Beyond {
        let (version, is_alike) = (read.version.as_ref(), read.standing == self.standing());
        let is_newer = |version: &String| Version::parse(&self.version) > Version::parse(version);
        // The FIRM it placed runs from the next start on.
        if read.proofs.contains(&Proof::Running) && version.is_some_and(is_newer) {
            return Beyond { version: true, standing: true };
        }
        // Some builds name the last release; some packages, another number.
        let may_differ = read.standing == Standing::Outdated || read.source == Source::Title;
        if read.is_told && !is_alike && may_differ && self.is_untouched(read.source, proof) {
            return Beyond { version: version.is_none(), standing: true };
        }
        let Some(version) = version else {
            return Beyond { version: is_alike || !read.is_told, standing: !read.is_told };
        };
        let is_read = read.is_told || (is_alike && self.is_of(version));
        Beyond { version: !is_read, standing: !is_read }
    }

    /// The app at `release` as the note alone tells it.
    fn recorded(&self, release: usize) -> Installed {
        Installed {
            release,
            proofs: Vec::new(),
            standing: self.standing(),
            version: Some(self.version.clone()).filter(|version| !version.is_empty()),
            source: Source::Record,
            judge: Source::Record,
            is_shared: false,
            is_told: false,
            readiness: None,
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
    look: &Look<'_>,
    (titles, has_title): (&Titles<'_>, &dyn Fn(u64) -> bool),
) -> Corrected {
    let is_signed = origin.is_signed();
    correct(&NotedApp::all(fs, noted, origin, look.releases), found, (look, titles.times), &|release, mark, id| {
        has_title(id) && !titles.is_lost(id, (mark, is_signed), Some((look.releases, release)))
    })
}

#[optimize(size)]
fn correct(
    apps: &[NotedApp],
    mut found: Vec<Installed>,
    (look, times): (&Look<'_>, &Times),
    has_title: &dyn Fn(usize, Mark, u64) -> bool,
) -> Corrected {
    let mut told = Vec::new();
    for app in apps {
        let release = app.release;
        let now = |id| titles::family(look.rows, id).map(|title| times.of(title));
        let tells =
            |path: &str| look.alone(release, &Proof::Path(path.into())).is_some_and(|read| read.version.is_some());
        let here = app.here(&|mark, id| has_title(release, mark, id), &now, &tells);
        // Its own copy speaks, whatever others stand beside it.
        let Some(Speaker { run, proof, says }) = here else { continue };
        let is_own = says != Says::Read;
        let place = found.binary_search_by_key(&release, |app| app.release);
        // The program was not placed by the note's runs.
        if !run.has_program && place.is_ok_and(|at| found[at].proofs.iter().any(shows_program)) {
            continue;
        }
        let every = place.ok().map(|at| found.remove(at));
        let (proofs, readiness) = every.as_ref().map_or_default(|app| (app.proofs.clone(), app.readiness));
        let title = if let Proof::Title(id) = proof { titles::family(look.rows, id) } else { None };
        let undone = (says == Says::Back).then(|| run.undone());
        let run = undone.as_ref().unwrap_or(run);
        // The table may not name the title its script installs.
        let every = every.filter(|app| !is_own && app.proofs.contains(&proof));
        let is_alone = every.is_none();
        let read = every.or_else(|| look.alone(release, &proof));
        let both = Beyond { version: is_own, standing: is_own };
        let tells = read.as_ref().filter(|_| is_own).map_or(both, |read| run.beyond(read, &proof));
        let is_alike = read.as_ref().and_then(|read| read.version.as_ref()).is_some_and(|version| run.is_of(version));
        told.push(Told {
            release,
            is_ahead: run.offered == Offered::Older && (tells.standing || tells.version || is_alike),
        });
        let record = run.recorded(release);
        let mut shown = read.unwrap_or_else(|| record.clone());
        if tells.version {
            (shown.version, shown.source) = (record.version, record.source);
        }
        if tells.standing {
            (shown.standing, shown.judge) = (record.standing, record.judge);
        }
        let proofs = joined(proofs, proof, is_alone);
        let readiness = readiness.or_else(|| title.and_then(|title| title.readiness));
        let readiness = readiness.or_else(|| found_apps::without_title(&look.releases[release], proofs.iter()));
        // Only the note tells which app a shared file is.
        found.insert(place.unwrap_or_else(|at| at), Installed { proofs, is_shared: false, readiness, ..shown });
    }
    Corrected { found, told }
}

impl NotedApps {
    /// Reads the note, and looks for what it names.
    pub fn read(fs: &dyn Fs, releases: &[Release]) -> NotedApps {
        NotedApps::of(fs, Noted::seen(fs), releases)
    }

    #[optimize(size)]
    pub(super) fn of(fs: &dyn Fs, noted: Noted, releases: &[Release]) -> NotedApps {
        let apps = NotedApp::all(fs, &noted, &Origin::Table, releases);
        let times = Times::read(fs, &noted);
        let is_partial = noted.is_partial(|id| times.at(id));
        let Noted { mut installed, mut unfinished } = noted;
        for runs in [&mut installed, &mut unfinished] {
            runs.retain(|run| run.origin != Origin::Table);
            // A program changed since is not that store's.
            runs.iter_mut().for_each(|run| run.placed.drop_changed_programs(fs));
        }
        NotedApps { apps, others: Noted { installed, unfinished }, times, is_partial }
    }

    pub(super) fn times(&self) -> &Times {
        &self.times
    }

    /// Whether `Notes::complete` finds something to complete.
    pub fn is_partial(&self) -> bool {
        self.is_partial
    }

    /// Whether an added store's app installed the title `id`.
    pub fn has_added(&self, id: u64) -> bool {
        self.others.all().any(|run| run.placed.has_title(id))
    }

    /// Whether another app's note holds what `proof` shows.
    fn is_of_another(&self, titles: &Titles<'_>, release: usize, proof: &Proof) -> bool {
        match proof {
            Proof::Title(id) => {
                let is_theirs =
                    |run: &note::Installed| run.mark(*id).is_some_and(|mark| !titles.is_lost(*id, (mark, false), None));
                let now = titles::family(titles.rows, *id).map_or_default(|title| titles.times.of(title));
                let is_its = |run: &Run| run.is_own(*id, now);
                let mut holding = self.apps.iter().filter(|app| app.runs.iter().any(is_its)).map(|app| app.release);
                let is_held = holding.clone().next().is_some() && !holding.any(|app| app == release);
                is_held || self.others.all().any(is_theirs)
            }
            Proof::Scanned(path) | Proof::Path(path) => self.others.is_file_of_another(&Origin::Table, path),
            Proof::Running => false,
        }
    }

    /// `found` with what notes alone tell, and those ahead.
    #[optimize(size)]
    pub fn corrected(&self, mut found: Vec<Installed>, look: &Look<'_>) -> (Vec<Installed>, Vec<usize>) {
        let titles = Titles { rows: look.rows, signed: look.releases, times: &self.times };
        for app in &mut found {
            let release = app.release;
            app.proofs.retain(|proof| !self.is_of_another(&titles, release, proof));
        }
        found.retain(|app| !app.proofs.is_empty());
        let has_title = |release, mark, id| {
            titles::family(look.rows, id).is_some() && !titles.is_lost(id, (mark, true), Some((look.releases, release)))
        };
        let Corrected { found, told } = correct(&self.apps, found, (look, &self.times), &has_title);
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
