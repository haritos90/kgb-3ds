//! Reads and queues the Store's work, off the screen thread.

use std::io;
use std::sync::{Arc, Mutex};

use server::failure::{Failure, Fault};
use server::homebrew::check;
use server::homebrew::fetch::{DATA_BASE, Trust};
use server::lock::LockExt;
use server::paths;
use server::platform::{Fs, Worker};
use server::state::{Note, Reach, State};
use server::storage::STORE_FILE;
use server::store::details::{Details, MOST_FILE_BYTES, Script};
use server::store::note::{Installed, Noted, Origin};
use server::store::removal::Removal;
use server::store::script::{Effect, Plan, Step};
use server::store::sources::order::hosts;
use server::store::{Order, Standing};
use server::titles::found::Proof;
use server::toast::Toast;

use super::sheet::{Found, Need};
use crate::app::{App, StoreOpener};
use crate::nav::Refusals;
use crate::platform::{Download, Platform};

/// An app as its store lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub origin: Origin,
    pub app: String,
    /// As the table writes it, and as screens show it.
    pub version: String,
    pub latest: String,
    pub released: String,
    /// The name of its details file.
    pub file: String,
    pub standing: Standing,
    /// The installed version; empty when unknown.
    pub installed: String,
    /// What shows that it is here.
    pub proofs: Vec<Proof>,
}

/// A script as a sheet offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub script: Script,
    /// Hosts it downloads from, each once.
    pub hosts: Vec<String>,
    /// Files it writes that the card already has.
    pub there: Vec<String>,
}

/// What an app offers to install.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub scripts: Vec<Offered>,
    /// The author's words before an install.
    pub before: Option<String>,
    /// The script of the form installed here.
    pub known: Option<usize>,
}

/// Why Update all leaves an app out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    /// Several scripts fit, and none is known here.
    Choice,
    /// Its scripts cannot run, or were not read.
    Fault(Fault),
}

/// What an update of one app runs.
pub type Ready = (Wanted, Result<Offered, Left>);

/// A removal, and whether undo keeps all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaves {
    pub removal: Removal,
    pub is_kept: bool,
}

/// What the Store's note tells of one app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    pub app: String,
    /// Files only an unfinished run placed; none once one finished.
    pub partial: Vec<String>,
}

/// Paths a script leaves a file at, or fills.
fn footprint(plan: &Plan, path: &str) -> bool {
    plan.effects().iter().any(|effect| match effect {
        Effect::Covers(own) | Effect::Moves { to: own, .. } => paths::is_same(own, path),
        Effect::Fills(own) => *own == "/" || paths::is_same(own, path) || paths::is_inside(own, path),
        Effect::Deletes(_) | Effect::Removes(_) => false,
    })
}

/// Whether `plan` places what `proof` found.
fn places(plan: &Plan, proof: &Proof) -> bool {
    match proof {
        Proof::Title(_) => plan.steps.iter().any(|step| matches!(step, Step::Install { .. })),
        Proof::Scanned(path) | Proof::Path(path) => footprint(plan, path),
        Proof::Running => false,
    }
}

impl Offered {
    /// `script` checked for `origin`, its files looked for.
    fn new(fs: &dyn Fs, script: &Script, origin: &Origin) -> Offered {
        let plan = script.plan.clone().and_then(|plan| plan.check(origin).map(|()| plan));
        let steps = plan.as_ref().map_or(&[][..], |plan| &plan.steps);
        let mut found: Vec<String> = Vec::new();
        for host in steps.iter().flat_map(hosts) {
            if !found.contains(&host) {
                found.push(host);
            }
        }
        let covered = plan.iter().flat_map(Plan::effects).filter_map(|effect| match effect {
            Effect::Covers(path) => Some(path),
            _ => None,
        });
        let there = covered.filter(|path| fs.stat(path).is_ok()).map(Into::into).collect();
        Offered { script: Script { plan, ..script.clone() }, hosts: found, there }
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.script.plan.as_ref().ok()
    }

    /// What installs it as `wanted`.
    pub fn order(&self, wanted: &Wanted) -> Option<Order> {
        Some(Order {
            origin: wanted.origin.clone(),
            app: wanted.app.clone(),
            script: self.script.name.clone(),
            version: wanted.version.clone(),
            released: wanted.released.clone(),
            plan: self.plan()?.clone(),
        })
    }
}

impl Offer {
    /// `details`' scripts for `wanted`, which `noted` may know.
    pub fn new(fs: &dyn Fs, details: &Details, wanted: &Wanted, noted: &Noted) -> Offer {
        let scripts: Vec<Offered> =
            details.scripts.iter().map(|script| Offered::new(fs, script, &wanted.origin)).collect();
        let run = noted.installed.iter().find(|run| run.is_of(&wanted.origin, &wanted.app));
        let by_name = |run: &Installed| {
            scripts.iter().position(|offered| offered.script.name == run.script && offered.plan().is_some())
        };
        let fits = |offered: &Offered| {
            offered.plan().is_some_and(|plan| wanted.proofs.iter().any(|proof| places(plan, proof)))
        };
        let only = || {
            let mut fitting = scripts.iter().enumerate().filter(|(_, offered)| fits(offered));
            fitting.next().filter(|_| fitting.next().is_none()).map(|(at, _)| at)
        };
        let known = run.and_then(by_name).or_else(only);
        Offer { known, before: details.before.clone(), scripts }
    }

    /// The row the sheet opens on.
    pub fn first(&self) -> usize {
        self.known.or_else(|| self.scripts.iter().position(|offered| offered.plan().is_some())).unwrap_or(0)
    }

    /// The script that needs no choice.
    fn sure(self) -> Result<Offered, Left> {
        let mut open = self.scripts.iter().enumerate().filter(|(_, offered)| offered.plan().is_some());
        let only = open.next().filter(|_| open.next().is_none()).map(|(at, _)| at);
        let Some(at) = self.known.or(only) else {
            let refused = self.scripts.into_iter().find_map(|offered| offered.script.plan.err());
            return Err(refused.filter(|_| self.known.is_none() && only.is_none()).map_or(Left::Choice, Left::Fault));
        };
        self.scripts.into_iter().nth(at).ok_or(Left::Choice)
    }
}

/// The details file read last, by its name.
type Kept = Arc<Mutex<Option<(String, Arc<Details>)>>>;

/// The card, the web and the Store, for a worker.
#[derive(Clone)]
pub struct Source {
    plat: Arc<dyn Platform>,
    fs: Arc<dyn Fs>,
    state: Arc<State>,
    opener: StoreOpener,
    refusals: Refusals,
    kept: Kept,
}

impl Source {
    pub fn of(app: &App) -> Source {
        let (plat, fs, state) = (app.plat.clone(), app.sd.clone(), app.state.clone());
        let (opener, refusals) = (app.store_opener(), app.refusals.clone());
        Source { plat, fs, state, opener, refusals, kept: Kept::default() }
    }

    /// The details file `file`, fetched unless it was the last.
    fn details(&self, web: &mut dyn Download, file: &str) -> Result<Arc<Details>, Fault> {
        let kept = self.kept.locked().as_ref().filter(|(name, _)| name == file).map(|(_, details)| details.clone());
        if let Some(details) = kept {
            return Ok(details);
        }
        let link = format!("{DATA_BASE}/apps/{file}.tsv");
        let body = web.get(&link, &mut |body| check::read_at_most(body, MOST_FILE_BYTES));
        let bytes = body.map_err(|error| error.fault())?.map_err(|failure| failure.fault())?;
        let details = Arc::new(Details::read(&bytes, file)?);
        *self.kept.locked() = Some((file.into(), details.clone()));
        Ok(details)
    }

    /// The Store's note; a card without one opens no Store.
    fn noted(&self) -> io::Result<Noted> {
        match self.fs.stat(STORE_FILE) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Noted::default()),
            _ => self.opener.open()?.noted(),
        }
    }

    /// The note; one that does not read is logged.
    fn noted_or_none(&self) -> Noted {
        self.state.log_err(self.noted(), |cause| Note::list_failed(STORE_FILE, cause)).unwrap_or_default()
    }

    pub fn read(&self, need: Need) -> Found {
        match need {
            Need::Offer(wanted) => Found::Offer(self.offer(&wanted)),
            Need::Every(apps) => Found::Every(self.every(apps)),
            Need::Leaves(wanted) => Found::Leaves(self.leaves(&wanted.origin, &wanted.app)),
        }
    }

    /// What `wanted` offers here.
    fn offer(&self, wanted: &Wanted) -> Result<Offer, Fault> {
        let details = self.details(self.plat.downloads(Trust::Public).as_mut(), &wanted.file)?;
        Ok(Offer::new(self.fs.as_ref(), &details, wanted, &self.noted_or_none()))
    }

    /// What an update of each of `apps` runs.
    fn every(&self, apps: Vec<Wanted>) -> Vec<Ready> {
        let (noted, mut web) = (self.noted_or_none(), self.plat.downloads(Trust::Public));
        let mut ready = |wanted: &Wanted| {
            let details = self.details(web.as_mut(), &wanted.file).map_err(Left::Fault)?;
            Offer::new(self.fs.as_ref(), &details, wanted, &noted).sure()
        };
        apps.into_iter()
            .map(|wanted| {
                let found = ready(&wanted);
                (wanted, found)
            })
            .collect()
    }

    /// What removing `origin`'s `app` takes and leaves.
    fn leaves(&self, origin: &Origin, app: &str) -> Result<Leaves, Fault> {
        let noted = self.noted().map_err(|error| Fault::of_io(&error))?;
        let removal = Removal::noted(self.fs.as_ref(), self.plat.as_ref(), &noted, origin, app)?;
        Ok(Leaves { is_kept: removal.is_kept(&self.state), removal })
    }

    /// Which apps of the table the Store placed.
    pub fn traces(&self) -> Vec<Trace> {
        let noted = self.noted_or_none();
        let mut traces: Vec<Trace> = Vec::new();
        for run in noted.all().filter(|run| run.origin.is_signed()) {
            let is_known = traces.iter().any(|trace| trace.app == run.app);
            if is_known {
                continue;
            }
            let own = || noted.all().filter(|other| other.is_of(&run.origin, &run.app));
            let files = own().flat_map(|own| own.placed.files()).filter(|file| !file.is_replaced);
            let partial = if own().all(|own| own.is_unfinished) {
                files.map(|file| file.path.clone()).collect()
            } else {
                Vec::new()
            };
            traces.push(Trace { app: run.app.clone(), partial });
        }
        traces
    }

    /// Deletes what `leaves` names; past undo when it says so.
    fn remove(&self, leaves: &Leaves) {
        match self.opener.open() {
            Ok(store) => store.remove(&leaves.removal, Reach::Anywhere, !leaves.is_kept),
            Err(error) => self.refusals.because(Toast::NotStarted, Failure::of_io(&error)),
        }
    }
}

impl Source {
    /// Starts removing what `leaves` names.
    pub fn start_removal(self, app: &App, leaves: Box<Leaves>) {
        if app.plat.spawn(Worker::Delete, Box::new(move || self.remove(&leaves))).is_err() {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }
}

/// Queues `orders` as installs; a refused one says why.
pub fn install(app: &App, orders: Vec<Order>) {
    let (opener, refusals) = (app.store_opener(), app.refusals.clone());
    let queue = move || {
        let store = match opener.open() {
            Ok(store) => store,
            Err(error) => return refusals.because(Toast::NotStarted, Failure::of_io(&error)),
        };
        for order in orders {
            if let Err(fault) = store.install(order) {
                refusals.because(Toast::NotStarted, fault.failure);
            }
        }
    };
    if app.plat.spawn(Worker::Lane, Box::new(queue)).is_err() {
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
}
