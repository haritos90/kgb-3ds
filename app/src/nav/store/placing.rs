//! What a worker reads and removes for the Store's sheets.

use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::failure::{Failure, Fault};
use server::homebrew::check;
use server::homebrew::fetch::{DATA_BASE, Trust};
use server::paths;
use server::platform::Fs;
use server::state::{Note, Reach, State};
use server::storage::STORE_FILE;
use server::store::details::{Details, MOST_FILE_BYTES, Script};
use server::store::note::{Installed, Noted, Origin, Owned, Placed};
use server::store::removal::Removal;
use server::store::script::{Effect, Plan, Step};
use server::store::sources::order::hosts;
use server::titles::found::Proof;
use server::toast::Toast;

use super::orders::{Leaves, Left, Offer, Offered, Ready, Trace, Wanted};
use super::sheet::{Found, Need};
use crate::app::StoreOpener;
use crate::nav::Refusals;
use crate::platform::{Download, Platform};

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

/// Whether `plan` brings a title for one, files for files.
fn is_formed(plan: &Plan, proof: &Proof) -> bool {
    let is_title = plan.steps.iter().any(|step| matches!(step, Step::Install { .. }));
    matches!(proof, Proof::Title(_)) == is_title
}

/// Whose files stand on the card, as the note tells.
struct Claims<'a> {
    fs: &'a dyn Fs,
    /// What `wanted`'s own runs placed.
    own: Owned,
    others: Vec<&'a Installed>,
}

impl<'a> Claims<'a> {
    fn new(fs: &'a dyn Fs, noted: &'a Noted, wanted: &Wanted) -> Claims<'a> {
        let others = noted.all().filter(|run| !run.is_of(&wanted.origin, &wanted.app)).collect();
        Claims { fs, own: Owned::new(noted.clone(), &wanted.origin, &wanted.app), others }
    }

    /// Whether something else of the card's goes with `path`.
    fn is_others(&self, path: &str) -> bool {
        match self.fs.stat(path) {
            Ok(found) if found.is_folder => self.holds_others(path),
            Ok(_) => !self.own.holds(path, &Placed::default()),
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    /// Whether `folder` holds a file that is not the app's.
    fn holds_others(&self, folder: &str) -> bool {
        let mut below = vec![folder.to_string()];
        while let Some(folder) = below.pop() {
            let mut is_own = true;
            let listed = self.fs.list(&folder, &mut |entry| {
                let path = paths::join(&folder, &entry.name);
                if entry.is_folder {
                    below.push(path);
                } else {
                    is_own = paths::is_junk(&path) || self.own.holds(&path, &Placed::default());
                }
                is_own
            });
            // What cannot be read may be anyone's.
            if !is_own || listed.is_err() {
                return true;
            }
        }
        false
    }

    /// Whether `effect` takes a file that is not the app's.
    fn loses(&self, effect: Effect<'_>) -> bool {
        match effect {
            Effect::Covers(path) | Effect::Deletes(path) | Effect::Removes(path) => self.is_others(path),
            Effect::Moves { from, to } => self.is_others(from) || self.is_others(to),
            // Only the run knows what an archive brings.
            Effect::Fills(path) => self.fs.stat(path).is_ok_and(|found| !found.is_folder) && self.is_others(path),
        }
    }

    /// Another app that has a file where `effect` changes one.
    fn sharing(&self, effect: Effect<'_>) -> Option<&str> {
        let paths = match effect {
            Effect::Covers(path) | Effect::Deletes(path) | Effect::Removes(path) | Effect::Fills(path) => [path, path],
            Effect::Moves { from, to } => [from, to],
        };
        let holder = self.others.iter().find(|run| paths.iter().any(|path| run.placed.holds(path)));
        holder.map(|run| run.app.as_str())
    }
}

impl Offered {
    /// `script` checked for `origin`, its files looked for.
    fn new(claims: &Claims<'_>, script: &Script, origin: &Origin) -> Offered {
        let plan = script.plan.clone().and_then(|plan| plan.check(origin).map(|()| plan));
        let steps = plan.as_ref().map_or(&[][..], |plan| &plan.steps);
        let mut found: Vec<String> = Vec::new();
        for host in steps.iter().flat_map(hosts) {
            if !found.contains(&host) {
                found.push(host);
            }
        }
        let effects = plan.as_ref().map_or_default(Plan::effects);
        let covered = effects.iter().filter_map(|effect| match effect {
            Effect::Covers(path) | Effect::Moves { to: path, .. } => Some(*path),
            _ => None,
        });
        let there = covered.filter(|path| claims.fs.stat(path).is_ok()).map(Into::into).collect();
        let takes_others = effects.iter().any(|effect| claims.loses(*effect));
        let shares_with = effects.iter().find_map(|effect| claims.sharing(*effect)).map(Into::into);
        Offered { script: Script { plan, ..script.clone() }, hosts: found, there, takes_others, shares_with }
    }
}

impl Offer {
    /// `details`' scripts for `wanted`, which `noted` may know.
    pub fn new(fs: &dyn Fs, details: &Details, wanted: &Wanted, noted: &Noted) -> Offer {
        let claims = Claims::new(fs, noted, wanted);
        let scripts: Vec<Offered> =
            details.scripts.iter().map(|script| Offered::new(&claims, script, &wanted.origin)).collect();
        let run = noted.installed.iter().find(|run| run.is_of(&wanted.origin, &wanted.app));
        let noted = run.and_then(|run| scripts.iter().position(|offered| offered.script.name == run.script));
        let fits = |offered: &Offered| {
            offered.plan().is_some_and(|plan| wanted.proofs.iter().any(|proof| places(plan, proof)))
        };
        let only = || {
            let mut fitting = scripts.iter().enumerate().filter(|(_, offered)| fits(offered));
            fitting.next().filter(|_| fitting.next().is_none()).map(|(at, _)| at)
        };
        // No other script stands in for a noted one.
        let known = noted.map_or_else(only, |at| scripts[at].plan().is_some().then_some(at));
        Offer { known, before: details.before.clone(), scripts }
    }

    /// The script for `wanted`'s own form, without a choice.
    fn sure(self, wanted: &Wanted) -> Result<Offered, Left> {
        let Offer { mut scripts, before, known } = self;
        let at = match known {
            Some(at) => at,
            // A script that cannot run may be the installed one.
            None => match scripts.iter().find_map(|offered| offered.script.plan.clone().err()) {
                Some(fault) => return Err(Left::Fault(fault)),
                None if scripts.len() > 1 => return Err(Left::Choice),
                None => 0,
            },
        };
        if at >= scripts.len() {
            return Err(Left::NotOffered);
        }
        let own = scripts.swap_remove(at);
        let is_same_form = |proof| own.plan().is_some_and(|plan| is_formed(plan, proof));
        if known.is_none() && !wanted.proofs.iter().any(is_same_form) {
            return Err(Left::Form);
        }
        if before.is_some_and(|words| !words.trim().is_empty()) {
            return Err(Left::Note);
        }
        match &own.shares_with {
            Some(other) => Err(Left::Shares(other.clone())),
            None if own.takes_others => Err(Left::TakesOthers),
            None => Ok(own),
        }
    }
}

/// A body that ends once its sheet closed.
struct Watched<'a> {
    body: &'a mut dyn Read,
    is_closed: &'a AtomicBool,
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.is_closed.load(Ordering::Acquire) {
            // `read_to_end` retries `Interrupted`.
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        self.body.read(buffer)
    }
}

/// The card, the web and the Store, for a worker.
#[derive(Clone)]
pub struct Source {
    pub(super) plat: Arc<dyn Platform>,
    pub(super) fs: Arc<dyn Fs>,
    pub(super) state: Arc<State>,
    pub(super) opener: StoreOpener,
    pub(super) refusals: Refusals,
    /// Its sheet closed: what it reads is wanted no more.
    pub(super) is_closed: Arc<AtomicBool>,
}

impl Source {
    /// Fetches the details file `file`.
    fn details(&self, web: &mut dyn Download, file: &str) -> Result<Details, Fault> {
        if self.is_closed.load(Ordering::Acquire) {
            return Err(Failure::ConnectionClosed.into());
        }
        let link = format!("{DATA_BASE}/apps/{file}.tsv");
        let body = web
            .get(&link, &mut |body| check::read_at_most(Watched { body, is_closed: &self.is_closed }, MOST_FILE_BYTES));
        let bytes = body.map_err(|error| error.fault())?.map_err(|failure| failure.fault())?;
        Details::read(&bytes, file)
    }

    /// The note; one that does not read is logged.
    fn noted_or_none(&self) -> Noted {
        self.state.log_err(self.opener.noted(), |cause| Note::list_failed(STORE_FILE, cause)).unwrap_or_default()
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
            if wanted.is_running {
                return Err(Left::Fault(Failure::RunningAppReplace.into()));
            }
            if wanted.file.is_empty() {
                return Err(Left::NotOffered);
            }
            let details = self.details(web.as_mut(), &wanted.file).map_err(Left::Unread)?;
            Offer::new(self.fs.as_ref(), &details, wanted, &noted).sure(wanted)
        };
        apps.into_iter()
            .take_while(|_| !self.is_closed.load(Ordering::Acquire))
            .map(|wanted| {
                let found = ready(&wanted);
                (wanted, found)
            })
            .collect()
    }

    /// What removing `origin`'s `app` takes and leaves.
    fn leaves(&self, origin: &Origin, app: &str) -> Result<Leaves, Fault> {
        let noted = self.opener.noted().map_err(|error| Fault::of_io(&error))?;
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
    pub(super) fn remove(&self, leaves: &Leaves) {
        match self.opener.open() {
            Ok(store) => store.remove(&leaves.removal, Reach::Anywhere, !leaves.is_kept),
            Err(error) => self.refusals.because(Toast::NotStarted, Failure::of_io(&error)),
        }
    }
}
