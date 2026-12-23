//! A script's steps, run in the install queue's turn.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io;
use std::iter::once;
use std::sync::Arc;

use super::bounds;
use super::consent::{Consent, picked_in};
use super::fetch::Web;
use super::follow::{Ask, Ending, Follow, Listed};
use super::ground::Ground;
use super::note::{Installed, Noted, Notes, Offered, Origin, Owned, Placed, every_file, folded};
use super::pattern::{Looks, Pattern};
use super::place;
use super::place::Output;
use super::release;
use super::scratch::{Found, Scratch};
use super::script::{Plan, Step, format};
use crate::archive::members::{self, Load, Unpacking};
use crate::card::{discard, metadata};
use crate::failure::{Failure, Fault, Result};
use crate::install::errand::{Errand, Turn};
use crate::paths;
use crate::platform::Fs;
use crate::pump;
use crate::state::{Note, State, Transfer, Versions, VersionsOf};
use crate::storage::STORE_FILE;
use crate::time;
use crate::undo;
use crate::version::Version;

mod theirs;

/// A script to run, as its app's page offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub origin: Origin,
    /// The app's name in its store.
    pub app: String,
    pub script: String,
    /// The version and day the table gives.
    pub version: String,
    pub released: String,
    pub plan: Plan,
    /// Files and folders of others that its sheet named.
    pub named: Vec<String>,
    /// Titles that the signed table gives the app.
    pub ids: Vec<u64>,
    /// Its sheet told of an older version.
    pub is_step_back: bool,
}

impl Order {
    /// What its row reads: its versions, and whether it updates.
    pub(super) fn versions(&self, noted: &Noted) -> Versions {
        let runs = noted.speakers(&self.origin, &self.app);
        let own = |run: &&Installed| run.is_of(&self.origin, &self.app) && run.script == self.script;
        let before = noted.installed.iter().find(own).or(runs.first().copied());
        let is_update = |run: &Installed| run.offered(&self.version, &self.released) != Offered::Older;
        let of = if before.is_some_and(is_update) { VersionsOf::AppUpdate } else { VersionsOf::App };
        Versions { from: before.and_then(|run| Version::parse(&run.version)), to: Version::parse(&self.version), of }
    }
}

/// An order with who follows it.
pub(super) struct Run {
    pub order: Order,
    pub follow: Arc<Follow>,
    pub notes: Arc<Notes>,
    /// Drops last: a run that never starts ends cancelled.
    pub ending: Ending,
}

/// Asks and waits for the answer; an error once cancelled.
fn answered(follow: &Follow, turn: &Turn<'_>, transfer: &Transfer, ask: Ask) -> Result<bool> {
    follow.ask(ask, || transfer.is_cancelled() || turn.is_closing()).ok_or_else(Fault::cancelled)
}

/// What follows a step.
enum Next {
    /// The step after this many more.
    After(usize),
    /// The script is done.
    End,
}

/// Which archive members a step takes, and where they go.
struct Members<'a> {
    wanted: &'a Pattern,
    to: &'a Output,
    looks: &'a Looks,
}

impl Members<'_> {
    /// Where the member `name` goes, if it is taken.
    fn place(&self, name: &str) -> io::Result<Option<String>> {
        self.wanted.after(name, self.looks)?.map(|rest| self.to.at(rest)).transpose()
    }
}

/// The steps as they run.
struct Work<'a, 't> {
    order: &'a Order,
    follow: &'a Follow,
    turn: &'a mut Turn<'t>,
    transfer: Arc<Transfer>,
    scratch: Scratch,
    placed: Placed,
    /// What stood on the card before.
    owned: Owned<'a>,
    consent: Consent<'a>,
    looks: Looks,
    load: Load,
    /// Where later steps put members of the archive just read.
    later: HashSet<String>,
    journal: Journal<'a>,
}

/// Keeps the note of a run true while it goes.
struct Journal<'a> {
    notes: &'a Notes,
    order: &'a Order,
    /// When the run began.
    when: u64,
    /// One failure to write says enough.
    has_failed: Cell<bool>,
}

impl Journal<'_> {
    /// Notes the run with what it `placed`.
    fn add(&self, fs: &dyn Fs, state: &State, placed: Placed, is_unfinished: bool) {
        let Order { origin, app, script, version, released, .. } = self.order;
        let [app, script, version, released] = [app, script, version, released].map(Clone::clone);
        let (origin, when) = (origin.clone(), self.when);
        let run = Installed { is_unfinished, is_gone: false, origin, app, script, version, released, when, placed };
        if let Err(error) = self.notes.add(fs, state, run)
            && !self.has_failed.replace(true)
        {
            state.log(Note::create_failed(STORE_FILE, Fault::of_io(&error)));
        }
    }
}

impl Errand for Run {
    #[optimize(size)]
    fn run(self: Box<Self>, turn: &mut Turn<'_>) -> Result<()> {
        let Run { order, follow, notes, ending: _ending } = *self;
        let journal = Journal { notes: &notes, order: &order, when: time::now(), has_failed: Cell::new(false) };
        follow.begin(turn.transfer().clone());
        // What this run puts into undo makes no room.
        let _hold = undo::hold(turn.fs(), turn.state());
        let transfer = turn.transfer().clone();
        let noted = notes.read(turn.fs(), turn.state());
        let noted = turn.state().log_err(noted, |cause| Note::list_failed(STORE_FILE, cause));
        let noted = noted.unwrap_or_default();
        // An earlier run in the queue may have installed it.
        transfer.set_versions(order.versions(&noted));
        let owned = Owned::new(&noted, &order.origin, &order.app);
        let mut work = Work {
            order: &order,
            follow: &follow,
            turn,
            transfer: transfer.clone(),
            scratch: Scratch::default(),
            placed: Placed::default(),
            owned,
            consent: Consent::new(&order.plan),
            looks: Looks::of(bounds::LOOKS),
            load: Load::of(bounds::FILES, bounds::BYTES),
            later: HashSet::new(),
            journal,
        };
        let ended = work.all();
        work.scratch.clear(work.turn.fs());
        let placed = std::mem::take(&mut work.placed);
        let ended = match ended {
            // A cancel outranks the failure it causes.
            Err(_) if transfer.is_cancelled() => Err(Fault::cancelled()),
            ended => ended,
        };
        work.journal.add(work.turn.fs(), work.turn.state(), placed, ended.is_err());
        follow.end(ended.clone());
        ended
    }
}

fn is_folder(fs: &dyn Fs, path: &str) -> Result<bool> {
    Ok(metadata(fs, path)?.is_some_and(|found| found.is_folder))
}

impl Work<'_, '_> {
    #[optimize(size)]
    fn all(&mut self) -> Result<()> {
        let mut next = 0;
        while let Some(step) = self.order.plan.steps.get(next) {
            pump::stop_if_cancelled(&self.transfer)?;
            self.follow.step(next + 1);
            match self.step(next, step)? {
                Next::After(passed) => next = next.saturating_add(passed).saturating_add(1),
                Next::End => break,
            }
        }
        // A file whose delete was passed over is kept.
        let left = self.scratch.left();
        self.land(self.order.plan.steps.len(), None, &left, &[])
    }

    #[optimize(size)]
    fn step(&mut self, at: usize, step: &Step) -> Result<Next> {
        match step {
            Step::Download { link, to } => self.download(at, link, to)?,
            Step::Release { project, file, to, takes_prereleases } => {
                let link = release::find(&self.web(), project, file, *takes_prereleases, &self.looks)?;
                self.download(at, &link, to)?;
            }
            Step::Extract { archive, members, to } => self.extract(at, archive, members, to)?,
            Step::Install { package } => self.install(package)?,
            Step::Delete { path } => self.delete(at, path)?,
            Step::Move { from, to } => self.rename(at, from, to)?,
            Step::MakeFolder { path } => self.land(at, None, &[], std::slice::from_ref(path))?,
            Step::RemoveFolder { path } => self.remove_folder(at, path)?,
            Step::Ask { question, passes, name } => {
                let ask = Ask::Store { text: question.clone(), name: name.clone() };
                return Ok(match (self.ask(ask)?, *passes) {
                    (true, _) => Next::After(0),
                    (false, 0) => Next::End,
                    (false, passes) => Next::After(passes),
                });
            }
            Step::Skip { steps } => return Ok(Next::After(*steps)),
        }
        Ok(Next::After(0))
    }

    fn web(&self) -> Web<'_> {
        let state: &State = self.turn.state();
        Web { system: self.turn.system(), fs: self.turn.fs(), state, transfer: &self.transfer, load: &self.load }
    }

    /// Changes the card through `change`, which notes what it placed.
    #[optimize(size)]
    fn change(&mut self, change: impl FnOnce(&Ground<'_>, &mut Placed) -> Result<()>) -> Result<()> {
        let Work { follow, turn, transfer, order, placed, owned, journal, consent, .. } = self;
        let may_lose = |paths: Vec<String>| {
            let untold = Listed::new(paths.iter().filter(|path| !consent.may_lose(path)));
            if untold.count == 0 { Ok(true) } else { answered(follow, turn, transfer, Ask::Lost(untold)) }
        };
        let coming = |coming| journal.add(turn.fs(), turn.state(), coming, true);
        let changed = change(&Ground::new(turn.fs(), turn.state(), &order.app, owned, &may_lose, &coming), placed);
        // Also what a change that failed had placed.
        journal.add(turn.fs(), turn.state(), placed.clone(), true);
        changed
    }

    fn ask(&self, ask: Ask) -> Result<bool> {
        answered(self.follow, self.turn, &self.transfer, ask)
    }

    /// Whether an unsigned store's script would change this app.
    fn is_kept_from(&self, path: &str) -> bool {
        !self.order.origin.is_signed() && place::is_loaded_here(path)
    }

    /// Refuses to change the file the app runs from.
    fn keep_program<'p>(&self, mut paths: impl Iterator<Item = &'p String>) -> Result<()> {
        let Some(own) = self.turn.system().own_program() else { return Ok(()) };
        match paths.find(|path| place::may_name(path, &own)) {
            Some(path) => Err(Fault { failure: Failure::RunningAppReplace, detail: Some(path.clone()) }),
            None => Ok(()),
        }
    }

    /// Asks about changes no one named; a No ends it.
    #[optimize(size)]
    fn agree<'p>(&mut self, into: Option<&str>, paths: impl Iterator<Item = &'p String> + Clone) -> Result<()> {
        self.keep_program(paths.clone())?;
        let is_told = |path: &&String| self.consent.is_unnamed(into, path) || self.is_kept_from(path);
        let told: Vec<&String> = paths.filter(is_told).collect();
        let found = Listed::new(told.iter().copied());
        if let Some(first) = found.first.first().filter(|_| !self.order.origin.is_signed()) {
            // An unsigned store never changes these.
            return Err(Fault { failure: Failure::ScriptUnsigned, detail: Some(first.clone()) });
        }
        if found.count > 0 && !self.ask(Ask::Guarded(found))? {
            return Err(Fault::cancelled());
        }
        self.consent.allow(told.into_iter().map(|path| folded(path)));
        Ok(())
    }

    /// Makes folders, then puts files at their paths.
    #[optimize(size)]
    fn land(&mut self, at: usize, into: Option<&str>, files: &[(String, String)], folders: &[String]) -> Result<()> {
        let later = std::mem::take(&mut self.later);
        // A folder already there is not changed.
        let is_new = |folder: &&String| !is_folder(self.turn.fs(), folder).unwrap_or(false);
        let folders = &folders.iter().filter(is_new).cloned().collect::<Vec<String>>()[..];
        if files.is_empty() && folders.is_empty() {
            return Ok(());
        }
        let paths = || files.iter().map(|(_, to)| to).chain(folders);
        self.agree(into, paths())?;
        self.spare(at, self.theirs(files.iter().map(|(_, to)| to).chain(&later).map(String::as_str)))?;
        self.change(|ground, placed| ground.land(files, folders, placed))?;
        for path in paths() {
            self.consent.filled(path);
        }
        for (_, path) in files {
            self.scratch.forget(self.turn.fs(), path);
        }
        Ok(())
    }

    /// Settles the one file at `aside`; a failure drops it.
    fn settle_one(&mut self, at: usize, aside: &str, to: &str) -> Result<()> {
        let landed = self.settle(at, None, vec![(aside.into(), to.into())], &[]);
        landed.inspect_err(|_| discard(self.turn.fs(), aside))
    }

    /// Keeps aside what a step after `at` deletes.
    #[optimize(size)]
    fn settle(
        &mut self,
        at: usize,
        into: Option<&str>,
        files: Vec<(String, String)>,
        folders: &[String],
    ) -> Result<()> {
        let deleted = self.order.plan.deleted_from(at + 1);
        let is_scratch = |(_, path): &(String, String)| deleted.contains(&folded(path));
        let (scratch, kept): (Vec<_>, Vec<_>) = files.into_iter().partition(is_scratch);
        for (aside, path) in scratch {
            self.scratch.hold(self.turn.fs(), &path, aside);
        }
        self.land(at, into, &kept, folders)
    }

    fn download(&mut self, at: usize, link: &str, to: &str) -> Result<()> {
        let aside = self.turn.scratch(paths::name(to));
        self.web().download(link, &aside)?;
        self.settle_one(at, &aside, to)
    }

    /// Where a step finds the file it names.
    fn source(&self, path: &str) -> Result<String> {
        match self.scratch.find(path) {
            Found::Aside(aside) => Ok(aside.into()),
            Found::Card if metadata(self.turn.fs(), path)?.is_some() => Ok(path.into()),
            Found::Card | Found::Gone => Err(Fault { failure: Failure::NotFound, detail: Some(path.into()) }),
        }
    }

    #[optimize(size)]
    fn extract(&mut self, at: usize, archive: &str, wanted: &Pattern, to: &Output) -> Result<()> {
        let source = self.source(archive)?;
        // Only the script's own name tells the format.
        let format = format(archive)?.ok_or(Failure::NotAnArchive)?;
        let aside = self.turn.scratch("members");
        let unpacking = Unpacking {
            fs: self.turn.fs(),
            state: self.turn.state(),
            transfer: &self.transfer,
            archive: &source,
            format,
            aside: &aside,
            load: &self.load,
        };
        let looks = &self.looks;
        let (members, deleted) = (Members { wanted, to, looks }, self.order.plan.deleted_from(at + 1));
        let steps = self.order.plan.steps[at + 1..].iter().filter_map(|step| match step {
            Step::Extract { archive: other, members: wanted, to } if paths::is_same(other, archive) => {
                Some(Members { wanted, to, looks })
            }
            _ => None,
        });
        // One question tells of all that the archive replaces.
        let (steps, later) = (steps.collect::<Vec<Members<'_>>>(), RefCell::new(HashSet::new()));
        let place = |name: &str| {
            for to in steps.iter().filter_map(|step| step.place(name).transpose()) {
                later.borrow_mut().insert(to?);
            }
            members.place(name)
        };
        let made = members::extract(&unpacking, &place)?;
        self.scratch.add_folder(aside);
        let mut later = later.into_inner();
        // A script may try several patterns on one archive.
        if made.is_empty() && later.is_empty() {
            return Err(Failure::NothingExtracted.into());
        }
        later.retain(|path| !deleted.contains(&folded(path)));
        self.later = later;
        let (files, folders): (Vec<_>, Vec<_>) = made.into_iter().partition(|member| member.aside.is_some());
        let files: Vec<(String, String)> =
            files.into_iter().filter_map(|member| Some((member.aside?, member.to))).collect();
        let folders: Vec<String> = folders.into_iter().map(|member| member.to).collect();
        self.settle(at, Some(to.start()), files, &folders)
    }

    fn install(&mut self, package: &str) -> Result<()> {
        let source = self.source(package)?;
        let title = self.install_from(&source, paths::name(package))?;
        self.placed.add_title(title);
        self.journal.add(self.turn.fs(), self.turn.state(), self.placed.clone(), true);
        Ok(())
    }

    fn delete(&mut self, at: usize, path: &str) -> Result<()> {
        if let Found::Aside(_) = self.scratch.find(path) {
            self.scratch.drop_file(self.turn.fs(), path);
            return Ok(());
        }
        let source = self.source(path)?;
        self.agree(None, once(&source))?;
        self.spare(at, self.theirs(once(source.as_str())))?;
        self.change(|ground, placed| ground.delete_file(&source, placed))
    }

    /// What changing `folder` touches: itself, and told files inside.
    fn touched(&self, folder: &str, roots: &[&str]) -> Result<Vec<String>> {
        let fs = self.turn.fs();
        let own = self.turn.system().own_program();
        let is_own = |path: &str| own.as_ref().is_some_and(|own| place::may_name(path, own));
        let is_told = |path: &str| place::is_named_alone(path) || self.is_kept_from(path) || is_own(path);
        let is_folder = is_folder(fs, folder)?;
        let inside = if is_folder { picked_in(fs, &self.transfer, folder, roots, is_told)? } else { Vec::new() };
        Ok(roots.iter().map(|root| (*root).into()).chain(inside).collect())
    }

    #[optimize(size)]
    fn rename(&mut self, at: usize, from: &str, to: &str) -> Result<()> {
        // The script's own file, or one of the card's.
        self.source(from)?;
        if let Some(aside) = self.scratch.take(from) {
            return self.settle_one(at, &aside, to);
        }
        let touched = self.touched(from, &[from, to])?;
        self.agree(None, touched.iter())?;
        let mut found = self.theirs_in(from)?;
        found.extend(self.theirs(once(to)));
        self.spare(at, found)?;
        self.change(|ground, placed| ground.rename(from, to, placed))?;
        self.consent.filled(to);
        self.scratch.forget(self.turn.fs(), to);
        Ok(())
    }

    /// Asks once for every folder the script removes.
    #[optimize(size)]
    fn remove_folder(&mut self, at: usize, path: &str) -> Result<()> {
        if !is_folder(self.turn.fs(), path)? {
            return Ok(());
        }
        let touched = self.touched(path, &[path])?;
        self.keep_program(touched.iter())?;
        let is_signed = self.order.origin.is_signed();
        if !is_signed {
            self.agree(None, touched.iter())?;
        }
        let is_own = |path: &str| self.owned.holds(self.turn.fs(), path, &self.placed);
        // Nothing but its own files needs no question.
        if !is_signed || !every_file(self.turn.fs(), path, is_own) {
            if !self.consent.is_answered(path) {
                let folders = self.folders_from(at)?;
                let may_go = self.ask(Ask::Remove(Listed::new(folders.iter())))?;
                self.consent.answered(folders, may_go);
            }
            if !self.consent.take(path) {
                return Ok(());
            }
        }
        // More may be inside once the question is answered.
        let touched = self.touched(path, &[path])?;
        self.agree(None, touched.iter())?;
        if !is_signed {
            self.spare(at, self.theirs_in(path)?)?;
        }
        self.change(|ground, placed| ground.delete(path, placed))
    }

    /// The folders step `at` and later ones remove, if there.
    #[optimize(size)]
    fn folders_from(&self, at: usize) -> Result<Vec<String>> {
        let mut found: Vec<String> = Vec::new();
        for step in self.order.plan.steps.iter().skip(at) {
            if let Step::RemoveFolder { path } = step
                && !found.iter().any(|folder| paths::is_same(folder, path))
                && is_folder(self.turn.fs(), path)?
            {
                found.push(path.clone());
            }
        }
        Ok(found)
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
