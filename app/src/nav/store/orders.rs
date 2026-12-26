//! What the sheets offer, and how it is ordered.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::failure::{Failure, Fault};
use server::paths;
use server::platform::Worker;
use server::state::Announced;
use server::store::details::Script;
use server::store::note::Origin;
use server::store::removal::Removal;
use server::store::script::{Effect, Plan, Step};
use server::store::sources::identity::StoreId;
use server::store::words::named;
use server::store::{Agreed, Order, Standing};
use server::titles::found::Proof;
use server::titles::{claimed, homebrew};
use server::toast::Toast;
use server::undo::Item;

use super::placing::Source;
use super::shelf::Shelf;
use crate::app::App;
use crate::nav::Signals;

/// Where a store tells an app's scripts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    Nowhere,
    /// In the signed table's details file of this name.
    File(String),
    /// In this row of an added store's own file.
    Row(Arc<Shelf>, u16),
}

/// An app as its store lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub origin: Origin,
    /// The added store's name; empty for the signed table.
    pub store: String,
    /// Its name, as runs and the note tell it.
    pub app: String,
    /// As the table writes it, and as screens show it.
    pub version: String,
    pub latest: String,
    pub released: String,
    pub told: Told,
    /// The Homebrew app that an added store's copies.
    pub twin: String,
    pub standing: Standing,
    /// The installed version; empty when unknown.
    pub installed: String,
    /// Whether KGB's record alone tells it and the standing.
    pub is_recorded: bool,
    /// What shows that it is here.
    pub proofs: Vec<Proof>,
    /// Titles the signed table gives it.
    pub ids: Vec<u64>,
    /// The names of its packages, by the same table.
    pub called: Vec<String>,
    /// It is this app, which its own updater replaces.
    pub is_running: bool,
}

/// What a script deletes, moved first or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    pub path: String,
    pub is_folder: bool,
}

/// A script as a sheet offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub script: Script,
    /// Hosts it downloads from, each once.
    pub hosts: Vec<String>,
    /// What the card has where it changes a file.
    pub there: Vec<String>,
    /// What it deletes, by the card's present names.
    pub gone: Vec<Gone>,
    /// The card's files that it may write over.
    pub replaced: Vec<String>,
    /// Files it replaces that undo has no room for.
    pub lost: Vec<String>,
    /// What a yes lets its archives write over.
    pub agreed: Agreed,
    /// Undo is on; it may still lack room for all.
    pub has_undo: bool,
    /// Whether it stops at a question of its own.
    pub asks: bool,
    /// Whether it takes a file that is not the app's.
    pub takes_others: bool,
    /// Found files it takes, which undo has to keep.
    pub by_hand: Vec<Item>,
    pub shares_with: Option<Shared>,
}

/// `app`'s own folder around `path` that unpacking into `into` fills.
pub fn own_folder<'p>(app: &str, into: &'p str, path: &'p str) -> Option<&'p str> {
    let ends = path.match_indices('/').map(|(at, _)| &path[..at]);
    // Other apps may share a folder without the app's name.
    let named = || ends.skip(1).find(|folder| claimed::is_same(paths::name(folder), app));
    let own = homebrew::folder_of(path).or_else(named)?;
    if fills(into, own) {
        return Some(own);
    }
    (paths::is_inside(own, into) && paths::is_inside(into, path)).then_some(into)
}

/// Whether an archive unpacked into `folder` may fill `path`.
pub fn fills(folder: &str, path: &str) -> bool {
    folder == "/" || paths::is_same(folder, path) || paths::is_inside(folder, path)
}

/// Paths a script leaves a file at, or fills.
pub fn footprint(plan: &Plan, path: &str) -> bool {
    plan.effects().iter().any(|effect| match effect {
        Effect::Covers(own) | Effect::Moves { to: own, .. } => paths::is_same(own, path),
        Effect::Fills(own) => fills(own, path),
        Effect::Deletes(_) | Effect::Removes(_) => false,
    })
}

/// Whether `plan` places what `proof` found.
pub fn places(plan: &Plan, proof: &Proof) -> bool {
    match proof {
        Proof::Title(_) => plan.steps.iter().any(|step| matches!(step, Step::Install { .. })),
        Proof::Scanned(path) | Proof::Path(path) => footprint(plan, path),
        Proof::Running => false,
    }
}

/// Whether `plan` brings a title for one, files for files.
pub fn is_formed(plan: &Plan, proof: &Proof) -> bool {
    let is_title = plan.steps.iter().any(|step| matches!(step, Step::Install { .. }));
    matches!(proof, Proof::Title(_)) == is_title
}

/// What starts the name of a script that joins others.
const ADD_ON_TAGS: [&str; 4] = ["[add-on]", "[optional]", "[extra]", "[assets]"];

/// An add-on's name without its tag; else none.
pub fn add_on(name: &str) -> Option<&str> {
    let name = name.trim_start();
    let is_tagged = |tag: &&&str| name.get(..tag.len()).is_some_and(|head| head.eq_ignore_ascii_case(tag));
    let tag = ADD_ON_TAGS.iter().find(is_tagged)?;
    // A name that is only a tag stays one.
    Some(name[tag.len()..].trim()).filter(|own| !own.is_empty()).or(Some(name))
}

/// Another app's file that a script changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    pub app: String,
    /// Empty where a title is what they share.
    pub path: String,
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
    /// Several scripts fit, or the known one asks something.
    Choice,
    /// Its only script brings another form than the installed one.
    Form,
    /// The author says something to read first.
    Note,
    /// It takes files that are not its own.
    TakesOthers,
    /// A file of it is this app's too.
    Shares(String),
    /// Its store tells nothing of how to install it.
    NotOffered,
    /// Its script cannot run here.
    Fault(Fault),
    /// Its details could not be read now.
    Unread(Fault),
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
    pub origin: Origin,
    pub app: String,
    pub version: String,
    /// Files only an unfinished run placed; none once one finished.
    pub partial: Vec<String>,
}

/// An order; a page may answer a plain one's questions.
pub struct Placing {
    pub order: Order,
    pub is_plain: bool,
}

impl Offered {
    pub fn plan(&self) -> Option<&Plan> {
        self.script.plan.as_ref().ok()
    }

    /// Whether it goes with the app's other scripts.
    pub fn is_add_on(&self) -> bool {
        add_on(&self.script.name).is_some()
    }

    /// Whether it changes nothing but the app's own files.
    pub fn is_plain(&self) -> bool {
        let is_own = !self.takes_others && self.by_hand.is_empty() && self.agreed.folders.is_empty();
        is_own && self.plan().is_some_and(|plan| plan.guarded().is_empty())
    }

    /// What the sheet told of `plan`, and what goes.
    #[optimize(size)]
    fn told(&self, plan: &Plan) -> (Vec<String>, Vec<String>) {
        let is_folder = |path: &str| self.gone.iter().any(|gone| gone.is_folder && paths::is_same(&gone.path, path));
        let (effects, deleted, written) = (plan.effects(), plan.gone(is_folder), plan.written());
        let is_changed = |path: &&String| {
            effects.iter().any(|effect| match effect {
                Effect::Covers(own) | Effect::Fills(own) | Effect::Deletes(own) => paths::is_same(own, path),
                Effect::Moves { from, to } => paths::is_same(from, path) || paths::is_same(to, path),
                Effect::Removes(_) => false,
            })
        };
        let is_deleted = |path: &&String| deleted.iter().any(|own| paths::is_same(own, path));
        let is_written = |path: &&String| written.iter().any(|own| paths::is_same(own, path));
        let is_taken = |path: &&String| footprint(plan, path) || deleted.iter().any(|own| fills(own, path));
        let by_hand = self.by_hand.iter().map(|file| &file.path);
        let named = self.there.iter().filter(is_changed).chain(by_hand.clone());
        let gone = self.gone.iter().map(|gone| &gone.path).filter(is_deleted);
        let gone = gone.chain(self.replaced.iter().filter(is_written)).chain(by_hand.filter(is_taken));
        (named.cloned().collect(), gone.cloned().collect())
    }

    /// What installs it as `wanted`, once its questions have `answers`.
    #[optimize(size)]
    pub fn order(&self, wanted: &Wanted, answers: &[bool]) -> Option<Placing> {
        let plan = self.plan()?.answered(answers)?;
        // A No takes back what the sheet told.
        let (named, gone) = self.told(&plan);
        let order = Order {
            origin: wanted.origin.clone(),
            app: wanted.app.clone(),
            script: self.script.name.clone(),
            version: wanted.version.clone(),
            released: wanted.released.clone(),
            plan,
            named,
            gone,
            agreed: self.agreed.clone(),
            ids: wanted.ids.clone(),
            called: wanted.called.clone(),
            titles: wanted.proofs.iter().filter_map(Proof::title).collect(),
            // An add-on's version is noted alone.
            installed: if self.is_add_on() || wanted.is_recorded { String::new() } else { wanted.installed.clone() },
            is_step_back: wanted.standing == Standing::Ahead && !wanted.installed.is_empty(),
        };
        Some(Placing { order, is_plain: self.is_plain() })
    }
}

impl Offer {
    /// The script the sheet opens on, never an add-on.
    pub fn first(&self) -> usize {
        let mains = || self.scripts.iter().enumerate().filter(|(_, offered)| !offered.is_add_on());
        let open = || mains().find(|(_, offered)| offered.plan().is_some()).or_else(|| mains().next());
        self.known.or_else(|| open().map(|(at, _)| at)).unwrap_or(0)
    }

    /// The script for `wanted`'s own form, without a choice.
    #[optimize(size)]
    pub fn sure(self, wanted: &Wanted) -> Result<Offered, Left> {
        let first = self.first();
        let Offer { mut scripts, before, known } = self;
        let mains = || scripts.iter().filter(|offered| !offered.is_add_on());
        let at = match known {
            Some(at) => at,
            // A script that cannot run may be the installed one.
            None => match mains().find_map(|offered| offered.script.plan.clone().err()) {
                Some(fault) => return Err(Left::Fault(fault)),
                None if mains().next().is_none() && !scripts.is_empty() => return Err(Left::Choice),
                // A file that an added store names proves little.
                None if mains().count() > 1 || !wanted.origin.is_signed() => return Err(Left::Choice),
                None => first,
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
            Some(other) => Err(Left::Shares(other.app.clone())),
            None if own.asks => Err(Left::Choice),
            None => Ok(own),
        }
    }
}

/// What workers read for sheets; `is_closed` stops them.
#[optimize(size)]
pub fn source(app: &App, is_closed: Arc<AtomicBool>) -> Source {
    Source {
        plat: app.plat.clone(),
        fs: app.sd.clone(),
        state: app.state.clone(),
        opener: app.store_opener(),
        stores: app.stores.clone(),
        refusals: app.refusals.clone(),
        apps: None,
        is_closed,
    }
}

/// Work on an app that no run tells of yet.
pub struct Task {
    pub origin: Origin,
    pub app: String,
    is_over: AtomicBool,
}

impl Task {
    fn new(origin: &Origin, app: &str) -> Arc<Task> {
        Arc::new(Task { origin: origin.clone(), app: app.into(), is_over: AtomicBool::new(false) })
    }

    /// Whether its worker is done; the note may tell more.
    pub fn is_over(&self) -> bool {
        self.is_over.load(Ordering::Acquire)
    }
}

/// Ends its tasks, also when no worker took them.
struct Doing(Vec<Arc<Task>>, &'static Signals);

impl Drop for Doing {
    fn drop(&mut self) {
        self.0.iter().for_each(|task| task.is_over.store(true, Ordering::Release));
        self.1.mark_finished();
    }
}

/// Queues `orders` as installs; a refused one says why.
#[optimize(size)]
pub fn install(app: &App, orders: Vec<Order>) -> Vec<Arc<Task>> {
    let tasks: Vec<Arc<Task>> = orders.iter().map(|order| Task::new(&order.origin, &order.app)).collect();
    // Listed now: a worker reads the card before it queues.
    let listed = |order: Order| (app.state.announce(&named(&order.app)), order);
    let orders: Vec<(Announced, Order)> = orders.into_iter().map(listed).collect();
    let (opener, stores) = (app.store_opener(), app.stores.clone());
    let (refusals, doing) = (app.refusals.clone(), Doing(tasks.clone(), app.signals));
    let queue = move || {
        // Dropped last: no row outlives its task.
        let _doing = doing;
        let orders = orders;
        let store = match opener.open() {
            Ok(store) => store,
            Err(error) => return refusals.because(Toast::NotStarted, Failure::of_io(&error)),
        };
        for (row, order) in orders {
            let queued = if order.origin.is_signed() {
                store.install(order, Some(row))
            } else {
                stores.install(&store, order, Some(row))
            };
            if let Err(fault) = queued {
                refusals.because(Toast::NotStarted, fault.failure);
            }
        }
    };
    if app.plat.spawn(Worker::Lane, Box::new(queue)).is_err() {
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
    tasks
}

/// Starts taking `id`'s store off, its waiting installs too.
#[optimize(size)]
pub fn forget(app: &App, id: StoreId) {
    let (opener, stores, refusals) = (app.store_opener(), app.stores.clone(), app.refusals.clone());
    let signals = app.signals;
    let work = move || {
        let store = opener.open().map_err(|error| Fault::of_io(&error));
        if let Err(fault) = store.and_then(|store| stores.remove(id, &store)) {
            refusals.because(Toast::NotStarted, fault.failure);
        }
        signals.mark_finished();
    };
    if app.plat.spawn(Worker::Delete, Box::new(work)).is_err() {
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
}

/// Starts removing what `leaves` names.
#[optimize(size)]
pub fn remove(app: &App, source: Source, leaves: Box<Leaves>) -> Arc<Task> {
    let task = Task::new(&leaves.removal.origin, &leaves.removal.app);
    let doing = Doing(vec![task.clone()], app.signals);
    let work = move || {
        let _doing = doing;
        source.remove(&leaves);
    };
    if app.plat.spawn(Worker::Delete, Box::new(work)).is_err() {
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
    task
}
