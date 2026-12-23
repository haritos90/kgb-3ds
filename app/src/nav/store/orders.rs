//! What the sheets offer, and how it is ordered.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::failure::{Failure, Fault};
use server::platform::Worker;
use server::store::details::Script;
use server::store::note::Origin;
use server::store::removal::Removal;
use server::store::script::Plan;
use server::store::{Order, Standing};
use server::titles::found::Proof;
use server::toast::Toast;
use server::undo::Item;

use super::placing::Source;
use crate::app::App;
use crate::nav::mark_finished;

/// An app as its store lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub origin: Origin,
    /// Its name, as runs and the note tell it.
    pub app: String,
    /// As the table writes it, and as screens show it.
    pub version: String,
    pub latest: String,
    pub released: String,
    /// The name of its details file; empty for none.
    pub file: String,
    pub standing: Standing,
    /// The installed version; empty when unknown.
    pub installed: String,
    /// What shows that it is here.
    pub proofs: Vec<Proof>,
    /// Titles the signed table gives it.
    pub ids: Vec<u64>,
    /// It is this app, which its own updater replaces.
    pub is_running: bool,
}

/// A script as a sheet offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub script: Script,
    /// Hosts it downloads from, each once.
    pub hosts: Vec<String>,
    /// What the card has where it changes a file.
    pub there: Vec<String>,
    /// Whether it stops at a question of its own.
    pub asks: bool,
    /// Whether it takes a file that is not the app's.
    pub takes_others: bool,
    /// Found files it takes, which undo has to keep.
    pub by_hand: Vec<Item>,
    /// Another app whose place it uses, by the note.
    pub shares_with: Option<String>,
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
    /// The note gives its place to this app.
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
    pub app: String,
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

    /// Whether it changes nothing but the app's own files.
    pub fn is_plain(&self) -> bool {
        let is_own = !self.takes_others && self.by_hand.is_empty();
        is_own && self.plan().is_some_and(|plan| plan.guarded().is_empty())
    }

    /// What installs it as `wanted`.
    #[optimize(size)]
    pub fn order(&self, wanted: &Wanted) -> Option<Placing> {
        let order = Order {
            origin: wanted.origin.clone(),
            app: wanted.app.clone(),
            script: self.script.name.clone(),
            version: wanted.version.clone(),
            released: wanted.released.clone(),
            plan: self.plan()?.clone(),
            named: self.there.iter().chain(self.by_hand.iter().map(|file| &file.path)).cloned().collect(),
            ids: wanted.ids.clone(),
            is_step_back: wanted.standing == Standing::Ahead && !wanted.installed.is_empty(),
        };
        Some(Placing { order, is_plain: self.is_plain() })
    }
}

impl Offer {
    /// The row the sheet opens on.
    pub fn first(&self) -> usize {
        self.known.or_else(|| self.scripts.iter().position(|offered| offered.plan().is_some())).unwrap_or(0)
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
        refusals: app.refusals.clone(),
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
struct Doing(Vec<Arc<Task>>);

impl Drop for Doing {
    fn drop(&mut self) {
        self.0.iter().for_each(|task| task.is_over.store(true, Ordering::Release));
        mark_finished();
    }
}

/// Queues `orders` as installs; a refused one says why.
#[optimize(size)]
pub fn install(app: &App, orders: Vec<Order>) -> Vec<Arc<Task>> {
    let tasks: Vec<Arc<Task>> = orders.iter().map(|order| Task::new(&order.origin, &order.app)).collect();
    let (opener, refusals, doing) = (app.store_opener(), app.refusals.clone(), Doing(tasks.clone()));
    let queue = move || {
        let _doing = doing;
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
    tasks
}

/// Starts removing what `leaves` names.
#[optimize(size)]
pub fn remove(app: &App, source: Source, leaves: Box<Leaves>) -> Arc<Task> {
    let task = Task::new(&leaves.removal.origin, &leaves.removal.app);
    let doing = Doing(vec![task.clone()]);
    let work = move || {
        let _doing = doing;
        source.remove(&leaves);
    };
    if app.plat.spawn(Worker::Delete, Box::new(work)).is_err() {
        app.refusals.because(Toast::NotStarted, Failure::NoThread);
    }
    task
}
