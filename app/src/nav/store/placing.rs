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
use server::store::homebrew::Apps;
use server::store::note::{Installed, Noted, Origin, Owned, Placed, every_file};
use server::store::noted::shows_program;
use server::store::place;
use server::store::removal::Removal;
use server::store::script::{Effect, Plan, Step};
use server::store::sources::Sources;
use server::store::sources::clash::Clashing;
use server::store::sources::order::hosts;
use server::store::sources::standing::{Clash, Console, Here};
use server::store::{Agreed, Store};
use server::titles::found::Proof;
use server::titles::homebrew;
use server::toast::Toast;
use server::undo::{Allowance, Item, Kind};

use super::orders::{Gone, Leaves, Left, Offer, Offered, Ready, Shared, Told, Trace, Wanted};
use super::orders::{fills, footprint, own_folder, places};
use super::sheet::{Found, Need};
use crate::app::StoreOpener;
use crate::nav::Refusals;
use crate::platform::{Download, Platform};

/// What one app and all others have on the card.
pub struct Claims<'a> {
    pub fs: &'a dyn Fs,
    /// What `wanted`'s own runs placed.
    pub own: Owned<'a>,
    /// Whether any run of `wanted` is noted.
    is_noted: bool,
    others: Vec<&'a Installed>,
    /// What undo still takes.
    pub room: Allowance,
}

impl<'a> Claims<'a> {
    pub fn new(fs: &'a dyn Fs, noted: &'a Noted, wanted: &'a Wanted, room: Allowance) -> Claims<'a> {
        let is_own = |run: &&Installed| run.is_of(&wanted.origin, &wanted.app);
        let others = noted.all().filter(|run| !is_own(run)).collect();
        let is_noted = noted.all().any(|run| is_own(&run));
        Claims { fs, own: Owned::new(noted, &wanted.origin, &wanted.app), is_noted, others, room }
    }

    /// Whether the app's runs placed `path`, or `by_hand` names it.
    fn is_own(&self, path: &str, by_hand: &[Item]) -> bool {
        self.own.holds(self.fs, path, &Placed::default()) || by_hand.iter().any(|file| paths::is_same(&file.path, path))
    }

    /// Whether to believe that the file `path` is `wanted`'s.
    fn is_believed(&self, wanted: &Wanted, plan: &Plan, path: &str) -> bool {
        // An added store can name any file of the card.
        let is_new = || self.is_noted && !self.own.files().any(|file| paths::is_same(&file.path, path));
        wanted.origin.is_signed() || (place::is_program(path) && footprint(plan, path) && !is_new())
    }

    /// The program that shows `wanted` here, and its side files.
    #[optimize(size)]
    fn by_hand(&self, wanted: &Wanted, plan: &Plan) -> Vec<Item> {
        let mut files = Vec::new();
        for proof in &wanted.proofs {
            let (Proof::Scanned(path) | Proof::Path(path)) = proof else { continue };
            if !self.is_believed(wanted, plan, path) {
                continue;
            }
            let Some(program) = self.fs.stat(path).ok().filter(|found| !found.is_folder) else { continue };
            files.push(Item::stored(Kind::Replaced, path, false, program.size));
            let beside = homebrew::side_files(self.fs, path);
            files.extend(beside.iter().map(|side| Item::stored(Kind::Replaced, &side.path, false, side.size)));
        }
        files.retain(|file| !self.is_own(&file.path, &[]));
        files
    }

    /// Whether something else of the card's goes with `path`.
    fn is_others(&self, path: &str, by_hand: &[Item]) -> bool {
        match self.fs.stat(path) {
            Ok(found) if found.is_folder => !every_file(self.fs, path, |path| self.is_own(path, by_hand)),
            Ok(_) => !self.is_own(path, by_hand),
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    /// Whether `plan` takes a file that is not the app's.
    #[optimize(size)]
    pub fn loses(&self, plan: &Plan, by_hand: &[Item]) -> bool {
        let is_others = |path| self.is_others(path, by_hand);
        plan.effects().iter().any(|effect| match *effect {
            Effect::Covers(path) | Effect::Deletes(path) | Effect::Removes(path) => is_others(path),
            Effect::Moves { from, to } => is_others(from) || is_others(to),
            // Only the run knows what else an archive brings.
            Effect::Fills(path) => match self.fs.stat(path) {
                Ok(found) if !found.is_folder => is_others(path),
                _ => self.has_changed(path, by_hand),
            },
        })
    }

    /// Whether an archive goes where a found program keeps more.
    fn meets_others(&self, plan: &Plan, by_hand: &[Item]) -> bool {
        plan.effects().iter().any(|effect| {
            let Effect::Fills(into) = *effect else { return false };
            by_hand.iter().filter_map(|file| homebrew::folder_of(&file.path)).any(|own| {
                let inner = if paths::is_inside(own, into) { into } else { own };
                fills(into, inner) && self.is_others(inner, by_hand)
            })
        })
    }

    /// Whether a noted file in `folder` is another now.
    fn has_changed(&self, folder: &str, by_hand: &[Item]) -> bool {
        let is_inside = |path: &str| folder == "/" || paths::is_inside(folder, path);
        let mut files = self.own.files().map(|file| file.path.as_str()).filter(|path| is_inside(path));
        files.any(|path| !self.is_own(path, by_hand) && self.fs.stat(path).is_ok())
    }

    /// Others' files among `replaced` that undo cannot keep.
    #[optimize(size)]
    pub fn lost(&self, replaced: &[String]) -> Vec<String> {
        let (mut room, mut lost) = (self.room, Vec::new());
        for path in replaced {
            let Ok(old) = self.fs.stat(path) else { continue };
            if !room.takes(&Item::stored(Kind::Replaced, path, false, old.size)) && !self.is_own(path, &[]) {
                lost.push(path.clone());
            }
        }
        lost
    }

    /// The app's folder, shown by `proof`, that unpacking fills.
    fn own_folder<'p>(&self, app: &str, into: &'p str, proof: &'p Proof) -> Option<&'p str> {
        let (Proof::Scanned(path) | Proof::Path(path)) = proof else { return None };
        let is_here = || self.fs.stat(path).is_ok_and(|found| !found.is_folder);
        // The note already tells of files a store placed.
        let is_noted = |own: &str| self.own.files().any(|file| paths::is_inside(own, &file.path));
        own_folder(app, into, path).filter(|own| is_here() && !place::is_guarded(own) && !is_noted(own))
    }

    /// The app's folders `effects` fill that no store placed.
    #[optimize(size)]
    pub fn unplaced(&self, wanted: &Wanted, effects: &[Effect<'_>]) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        // An added store can name any file of the card.
        for proof in wanted.proofs.iter().filter(|_| wanted.origin.is_signed()) {
            for effect in effects {
                if let Effect::Fills(into) = *effect
                    && let Some(own) = self.own_folder(&wanted.app, into, proof)
                    && !found.iter().any(|known| paths::is_same(known, own))
                {
                    found.push(own.into());
                }
            }
        }
        found
    }

    /// Whether the card has nothing at `path`; false when unreadable.
    pub fn is_absent(&self, path: &str) -> bool {
        self.fs.stat(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    }

    /// Whether `plan` stops at a question that no sheet answers.
    pub fn asks(&self, plan: &Plan) -> bool {
        plan.steps.iter().any(|step| matches!(step, Step::Ask { .. }))
            || plan.effects().iter().any(|effect| matches!(effect, Effect::Removes(path) if self.is_others(path, &[])))
    }

    /// Whether `own` runs without a question, undo having `room`.
    #[optimize(size)]
    pub fn allows(&self, own: &mut Offered, wanted: &Wanted, room: &mut Allowance) -> bool {
        let Ok(plan) = &own.script.plan else { return true };
        let by_hand = self.by_hand(wanted, plan);
        if (own.takes_others && self.loses(plan, &by_hand)) || self.meets_others(plan, &by_hand) {
            return false;
        }
        let is_taken = own.takes_others || by_hand.iter().any(|file| footprint(plan, &file.path));
        if !is_taken {
            return true;
        }
        let mut left = *room;
        let is_kept = by_hand.iter().all(|file| left.takes(file));
        if is_kept {
            (*room, own.by_hand) = (left, by_hand);
        }
        is_kept
    }

    /// Another app that has a file where `effect` changes one.
    #[optimize(size)]
    pub fn sharing(&self, effect: Effect<'_>) -> Option<Shared> {
        let (taken, put) = match effect {
            Effect::Deletes(path) | Effect::Removes(path) => (Some(path), None),
            Effect::Covers(path) | Effect::Fills(path) => (None, Some(path)),
            Effect::Moves { from, to } => (Some(from), Some(to)),
        };
        // A new copy of a file of both serves both.
        let put = put.filter(|path| !self.is_own(path, &[]));
        self.others.iter().find_map(|run| {
            let path = taken.into_iter().chain(put).find(|path| run.placed.holds(path))?;
            Some(Shared { app: run.app.clone(), path: path.into() })
        })
    }
}

impl Offered {
    /// `script` checked for `origin`, its files looked for.
    #[optimize(size)]
    fn new(claims: &Claims<'_>, script: &Script, wanted: &Wanted, others: Option<&[String]>) -> Offered {
        let origin = &wanted.origin;
        let is_folder = |path: &str| claims.fs.stat(path).is_ok_and(|found| found.is_folder);
        let plan = script.plan.clone().and_then(|plan| plan.check(origin).map(|()| plan.on_card(is_folder)));
        let steps = plan.as_ref().map_or(&[][..], |plan| &plan.steps);
        let mut found: Vec<String> = Vec::new();
        for host in steps.iter().flat_map(hosts) {
            if !found.contains(&host) {
                found.push(host);
            }
        }
        let effects = plan.as_ref().map_or_default(Plan::effects);
        let changed = effects.iter().flat_map(|effect| match *effect {
            Effect::Covers(path) => [Some(path), None],
            Effect::Moves { from, to } => [Some(from), Some(to)],
            // A folder names none of the files in it.
            Effect::Fills(path) | Effect::Deletes(path) if !is_folder(path) => [Some(path), None],
            Effect::Fills(_) | Effect::Deletes(_) | Effect::Removes(_) => [None, None],
        });
        let there = changed.flatten().filter(|path| claims.fs.stat(path).is_ok()).map(Into::into).collect();
        let gone = plan.as_ref().map_or_default(|plan| plan.gone(is_folder)).into_iter();
        let gone = gone.filter(|path| !claims.is_absent(path));
        let gone = gone.map(|path| Gone { is_folder: is_folder(&path), path }).collect();
        let is_file = |path: &&str| claims.fs.stat(path).is_ok_and(|found| !found.is_folder);
        let written = effects.iter().filter_map(|effect| match *effect {
            Effect::Covers(path) | Effect::Fills(path) | Effect::Moves { to: path, .. } => Some(path),
            Effect::Deletes(_) | Effect::Removes(_) => None,
        });
        let replaced: Vec<String> = written.filter(is_file).map(Into::into).collect();
        let lost = claims.lost(&replaced);
        // Without the list, no app's files can be spared.
        let folders = others.map_or_default(|_| claims.unplaced(wanted, &effects));
        let is_beside = |path: &&String| folders.iter().any(|folder| paths::is_inside(folder, path));
        let beside = others.unwrap_or_default().iter().filter(is_beside).cloned().collect();
        let agreed = Agreed { folders, beside };
        let has_undo = !claims.room.is_empty();
        let asks = plan.as_ref().is_ok_and(|plan| claims.asks(plan));
        let takes_others = plan.as_ref().is_ok_and(|plan| claims.loses(plan, &[]));
        let shares_with = effects.iter().find_map(|effect| claims.sharing(*effect));
        let script = Script { plan, ..script.clone() };
        Offered {
            script,
            hosts: found,
            there,
            gone,
            replaced,
            lost,
            agreed,
            has_undo,
            asks,
            takes_others,
            by_hand: Vec::new(),
            shares_with,
        }
    }
}

/// The note, and the other apps' paths once listed.
type About<'a> = (&'a Noted, Option<&'a [String]>);

impl Offer {
    /// `details`' scripts for `wanted`, which `noted` may know.
    #[optimize(size)]
    fn new(claims: &Claims<'_>, details: &Details, wanted: &Wanted, (noted, others): About<'_>) -> Offer {
        let scripts: Vec<Offered> =
            details.scripts.iter().map(|script| Offered::new(claims, script, wanted, others)).collect();
        let runs = noted.speakers(&wanted.origin, &wanted.app);
        let is_shown = wanted.proofs.iter().any(shows_program);
        let has_title = |title: &u64| wanted.proofs.contains(&Proof::Title(*title));
        let is_there =
            |run: &&&Installed| run.placed.titles().iter().any(has_title) || run.placed.proof(claims.fs).is_some();
        let run = runs.iter().find(is_there).or(runs.first()).filter(|run| run.placed.has_program() || !is_shown);
        // An add-on tells nothing of the form its app has.
        let mains = || scripts.iter().enumerate().filter(|(_, offered)| !offered.is_add_on());
        let noted = run.and_then(|run| mains().find(|(_, offered)| offered.script.name == run.script));
        // No plan tells which title its package holds.
        let is_telling = |proof: &&Proof| {
            wanted.origin.is_signed() || !matches!(proof, Proof::Title(id) if !claims.own.has_title(*id))
        };
        let telling: Vec<&Proof> = wanted.proofs.iter().filter(is_telling).collect();
        let fits =
            |offered: &Offered| offered.plan().is_some_and(|plan| telling.iter().any(|proof| places(plan, proof)));
        let only = || {
            let mut fitting = mains().filter(|(_, offered)| fits(offered));
            fitting.next().filter(|_| fitting.next().is_none()).map(|(at, _)| at)
        };
        // No other script stands in for a noted one.
        let known = noted.map_or_else(only, |(at, offered)| offered.plan().is_some().then_some(at));
        Offer { known, before: details.before.clone(), scripts }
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
    pub(super) stores: Arc<Sources>,
    pub(super) refusals: Refusals,
    /// The apps found here, once they were looked for.
    pub(super) apps: Option<Arc<Apps>>,
    /// Its sheet closed: what it reads is wanted no more.
    pub(super) is_closed: Arc<AtomicBool>,
}

impl Source {
    /// What `link` holds, at most `most` bytes.
    #[optimize(size)]
    pub(super) fn fetched(&self, web: &mut dyn Download, link: &str, most: usize) -> Result<Vec<u8>, Fault> {
        if self.is_closed.load(Ordering::Acquire) {
            return Err(Failure::ConnectionClosed.into());
        }
        let is_closed = &self.is_closed;
        let body = web.get(link, &|| is_closed.load(Ordering::Acquire), &mut |body| {
            check::read_at_most(Watched { body, is_closed }, most)
        });
        body.map_err(|error| error.fault())?.map_err(|failure| failure.fault())
    }

    /// Fetches the details file `file`.
    pub(super) fn details(&self, web: &mut dyn Download, file: &str) -> Result<Details, Fault> {
        let bytes = self.fetched(web, &format!("{DATA_BASE}/apps/{file}.tsv"), MOST_FILE_BYTES)?;
        Details::read(&bytes, file)
    }

    /// The note; one that does not read is logged.
    fn noted_or_none(&self) -> Noted {
        self.state.log_err(self.opener.noted(), |cause| Note::list_failed(STORE_FILE, cause)).unwrap_or_default()
    }

    /// What undo still takes; nothing when it cannot tell.
    fn room(&self) -> Allowance {
        Allowance::now(self.fs.as_ref(), &self.state).unwrap_or_default()
    }

    pub fn read(&self, need: Need) -> Found {
        match need {
            Need::Offer(wanted) => Found::Offer(self.offer(&wanted)),
            Need::Every(apps) => Found::Every(self.every(apps)),
            Need::Leaves(wanted) => Found::Leaves(self.leaves(&wanted.origin, &wanted.app)),
        }
    }

    /// What the app at `told` says of itself.
    pub(super) fn told(&self, told: &Told) -> Result<Details, Fault> {
        match told {
            Told::Nowhere => Ok(Details::default()),
            Told::File(file) => self.details(self.plat.downloads(Trust::Public).as_mut(), file),
            Told::Row(shelf, row) => Ok(self.stores.open(shelf.id, &shelf.catalogue, usize::from(*row))?.app.details),
        }
    }

    /// What `wanted` offers here.
    fn offer(&self, wanted: &Wanted) -> Result<Offer, Fault> {
        let mut web = self.plat.downloads(Trust::Public);
        let (noted, room) = (self.noted_or_none(), self.room());
        self.offered(web.as_mut(), &Claims::new(self.fs.as_ref(), &noted, wanted, room), wanted, &noted)
    }

    /// As `offer`, by its details, from where they are told.
    #[optimize(size)]
    fn offered(
        &self,
        web: &mut dyn Download,
        claims: &Claims<'_>,
        wanted: &Wanted,
        noted: &Noted,
    ) -> Result<Offer, Fault> {
        let others = self.apps.as_ref().map(|apps| apps.paths_of_others(&wanted.app));
        let about = (noted, others.as_deref());
        let (shelf, row) = match &wanted.told {
            Told::Nowhere => return Ok(Offer::default()),
            Told::File(file) => return Ok(Offer::new(claims, &self.details(web, file)?, wanted, about)),
            Told::Row(shelf, row) => (shelf, usize::from(*row)),
        };
        let opened = self.stores.open(shelf.id, &shelf.catalogue, row)?;
        let mut offer = Offer::new(claims, &opened.app.details, wanted, about);
        let console = Console { fs: claims.fs, here: &Here::default(), notes: noted, signed: &shelf.signed.releases };
        for (at, offered) in offer.scripts.iter_mut().enumerate().filter(|(_, own)| own.shares_with.is_none()) {
            // Its twin is named as such already.
            let is_twin = |clash: &Clashing| clash.origin.is_signed() && clash.app == wanted.twin;
            let clash = opened.script_clash(at, &console);
            let clash = clash.filter(|clash| clash.by != Clash::Name && !is_twin(clash));
            offered.shares_with = clash.map(|clash| Shared { app: clash.app, path: clash.path });
        }
        Ok(offer)
    }

    /// What an update of each of `apps` runs.
    #[optimize(size)]
    fn every(&self, apps: Vec<Wanted>) -> Vec<Ready> {
        let (noted, mut web) = (self.noted_or_none(), self.plat.downloads(Trust::Public));
        let mut room = self.room();
        let mut ready = |wanted: &Wanted| {
            if wanted.is_running {
                return Err(Left::Fault(Failure::RunningAppReplace.into()));
            }
            let claims = Claims::new(self.fs.as_ref(), &noted, wanted, room);
            let offer = self.offered(web.as_mut(), &claims, wanted, &noted).map_err(Left::Unread)?;
            let mut own = offer.sure(wanted)?;
            if claims.allows(&mut own, wanted, &mut room) { Ok(own) } else { Err(Left::TakesOthers) }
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

    /// Which apps the Store left something of.
    #[optimize(size)]
    pub fn traces(&self) -> Vec<Trace> {
        let noted = self.noted_or_none();
        let mut traces: Vec<Trace> = Vec::new();
        for run in noted.all() {
            let is_known = traces.iter().any(|trace| trace.app == run.app && trace.origin == run.origin);
            if is_known {
                continue;
            }
            let own = || noted.all().filter(|other| other.is_of(&run.origin, &run.app));
            let mut paths = own().flat_map(|own| own.placed.files()).map(|file| &file.path);
            // One file tells; without any, folders or titles may.
            if !paths.any(|path| self.fs.stat(path).is_ok())
                && Removal::noted(self.fs.as_ref(), self.plat.as_ref(), &noted, &run.origin, &run.app)
                    .is_ok_and(|removal| removal.is_gone())
            {
                continue;
            }
            let is_there = |placed: &Placed, path: &str| placed.is_new(path) && placed.owns(self.fs.as_ref(), path);
            let files = own().flat_map(|own| own.placed.files().map(move |file| (&own.placed, &file.path)));
            let partial = if own().all(|own| own.is_unfinished) {
                files.filter(|(placed, path)| is_there(placed, path)).map(|(_, path)| path.clone()).collect()
            } else {
                Vec::new()
            };
            let last = own().find(|own| !own.is_unfinished).unwrap_or(run);
            let (origin, app, version) = (run.origin.clone(), run.app.clone(), last.version.clone());
            traces.push(Trace { origin, app, version, partial });
        }
        traces
    }

    /// Deletes what `leaves` names; past undo when it says so.
    pub(super) fn remove(&self, leaves: &Leaves) {
        let remove = |store: Arc<Store>| store.remove(&leaves.removal, Reach::Anywhere, !leaves.is_kept);
        if let Err(error) = self.opener.open().and_then(remove) {
            self.refusals.because(Toast::NotStarted, Failure::of_io(&error));
        }
    }
}
