//! A script's run as screens follow, answer and cancel it.

use std::sync::{Arc, Condvar, Mutex};

use super::note::{Holder, Origin};
use super::order::Order;
use super::place;
use super::script::Step;
use crate::failure::{Fault, Result};
use crate::lock::{CondvarExt, LockExt};
use crate::period::ANSWER_POLL;
use crate::state::{Leg, StepKind, Transfer};
use crate::version::Version;

/// The most paths a question lists.
pub const MOST_LISTED: usize = 200;

/// The paths a question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// At most `MOST_LISTED`; start-up programs come first.
    pub first: Vec<String>,
    /// How many there are.
    pub count: usize,
}

impl Listed {
    pub(super) fn new<'p>(paths: impl Iterator<Item = &'p String>) -> Listed {
        let (starting, other): (Vec<_>, Vec<_>) = paths.partition(|path| place::is_named_alone(path));
        let count = starting.len() + other.len();
        let mut first = Vec::with_capacity(count.min(MOST_LISTED));
        for path in starting {
            if first.len() >= MOST_LISTED {
                break;
            }
            first.push(path.clone());
        }
        for path in other {
            if first.len() >= MOST_LISTED {
                break;
            }
            first.push(path.clone());
        }
        Listed { first, count }
    }
}

/// A file that is not the app's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub path: String,
    /// Another store's app; none for a person's file.
    pub holder: Option<Holder>,
    /// Undo could not bring it back.
    pub is_lost: bool,
}

/// Files of others that a question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theirs {
    /// At most `MOST_LISTED`: one of each app, then lost ones.
    pub first: Vec<Held>,
    /// How many there are, and how many stores placed.
    pub count: usize,
    pub placed: usize,
    /// How many of them undo could not bring back.
    pub lost: usize,
    /// Whether undo could bring back each of them.
    pub has_undo: bool,
    /// Each is written over, none is moved or deleted.
    pub is_replaced: bool,
}

impl Theirs {
    pub(super) fn new(files: Vec<Held>, has_undo: bool, is_replaced: bool) -> Theirs {
        let (count, mut seen) = (files.len(), Vec::new());
        let placed = files.iter().filter(|file| file.holder.is_some()).count();
        let lost = files.iter().filter(|file| file.is_lost).count();
        let (mut first, mut other): (Vec<Held>, Vec<Held>) = files.into_iter().partition(|file| {
            let is_new = !seen.contains(&file.holder);
            seen.extend(is_new.then(|| file.holder.clone()));
            is_new
        });
        other.sort_by_key(|file| !file.is_lost);
        first.extend(other);
        first.truncate(MOST_LISTED);
        Theirs { first, count, placed, lost, has_undo, is_replaced }
    }
}

/// An installed title that a package would replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    pub title: u64,
    /// As the console lists it, when it does.
    pub name: Option<String>,
    pub installed: Version,
    /// The version the package brings.
    pub package: Version,
    /// The other store's app that installed it, when noted.
    pub holder: Option<Holder>,
}

impl Replaced {
    pub fn is_older(&self) -> bool {
        self.package < self.installed
    }
}

/// A game that an update or DLC package would change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub game: u64,
    /// As the console lists it, when it does.
    pub name: Option<String>,
}

/// What a run asks before it goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Whether these folders may go, with all inside.
    Remove(Listed),
    /// Whether these start-up or system files may land.
    Guarded(Listed),
    /// Whether these may go for good: undo cannot keep them.
    Lost(Listed),
    /// Whether a package may replace this title.
    Title(Replaced),
    /// Whether a package may add to this game.
    Game(Changed),
    /// Whether these files of others may change.
    Theirs(Theirs),
    /// The store's own words.
    Store {
        text: String,
        /// What the store calls the answer.
        name: Option<String>,
    },
}

/// A question, numbered so late answers meet no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub number: u32,
    /// Shared, so a look copies no text.
    pub ask: Arc<Ask>,
}

/// Where a run stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Another install runs first.
    Waiting,
    Running,
    /// It waits for `Follow::answer`.
    Asking(Question),
    Ended(Result<()>),
}

/// A run at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub phase: Phase,
    /// The step it is at; zero before the first.
    pub step: usize,
    pub steps: usize,
    /// Bytes of the last download, unpacking or install.
    pub done: u64,
    /// Zero when unknown.
    pub total: u64,
}

/// What the row says during `step`; none for small ones.
fn kind(step: &Step) -> Option<StepKind> {
    match step {
        Step::Download { .. } | Step::Release { .. } => Some(StepKind::Download),
        Step::Extract { .. } => Some(StepKind::Unpack),
        Step::Install { .. } => Some(StepKind::Install),
        Step::Delete { .. }
        | Step::Move { .. }
        | Step::MakeFolder { .. }
        | Step::RemoveFolder { .. }
        | Step::Ask { .. }
        | Step::Skip { .. } => None,
    }
}

/// Each step's place among its kind, small steps passed over.
fn legs(steps: &[Step]) -> Box<[Option<Leg>]> {
    let kinds = steps.iter().enumerate().filter_map(|(at, step)| Some((at, kind(step)?)));
    let kinds: Vec<(usize, StepKind)> = kinds.collect();
    let (mut legs, mut left) = (vec![None; steps.len()], kinds.len());
    for like in kinds.chunk_by(|one, next| one.1 == next.1) {
        left -= like.len();
        for (at, (step, kind)) in like.iter().enumerate() {
            legs[*step] = Some(Leg { kind: *kind, at: at as u8, of: like.len() as u8, is_last: left == 0 });
        }
    }
    legs.into()
}

struct Stand {
    phase: Phase,
    step: usize,
    /// The row that cancels it: waiting, then running.
    row: Option<Arc<Transfer>>,
    is_running: bool,
    is_cancelled: bool,
    asked: u32,
    answer: Option<bool>,
}

/// One queued run, shared by its worker and the screens.
pub struct Follow {
    /// The store whose words its questions show.
    pub origin: Origin,
    pub app: String,
    pub script: String,
    version: String,
    /// What the row says at each step, small ones aside.
    legs: Box<[Option<Leg>]>,
    stand: Mutex<Stand>,
    wake: Condvar,
}

impl Follow {
    pub(super) fn new(order: &Order) -> Follow {
        let stand = Stand {
            phase: Phase::Waiting,
            step: 0,
            row: None,
            is_running: false,
            is_cancelled: false,
            asked: 0,
            answer: None,
        };
        Follow {
            origin: order.origin.clone(),
            app: order.app.clone(),
            script: order.script.clone(),
            version: order.version.clone(),
            legs: legs(&order.plan.steps),
            stand: Mutex::new(stand),
            wake: Condvar::new(),
        }
    }

    pub fn look(&self) -> Look {
        let stand = self.stand.locked();
        let (done, total) = stand.row.as_ref().filter(|_| stand.is_running).map_or((0, 0), |row| row.progress());
        Look { phase: stand.phase.clone(), step: stand.step, steps: self.legs.len(), done, total }
    }

    /// Its row in the list of jobs, waiting or running.
    pub fn row(&self) -> Option<Arc<Transfer>> {
        self.stand.locked().row.clone()
    }

    /// Whether both run the same script of the same release.
    pub(super) fn is_same(&self, other: &Follow) -> bool {
        let is_same_app = self.origin == other.origin && self.app == other.app;
        is_same_app && self.script == other.script && self.version == other.version
    }

    pub fn is_ended(&self) -> bool {
        matches!(self.stand.locked().phase, Phase::Ended(_))
    }

    /// Answers question `number`; false when it is no longer asked.
    pub fn answer(&self, number: u32, is_yes: bool) -> bool {
        let mut stand = self.stand.locked();
        let is_asked = matches!(&stand.phase, Phase::Asking(question) if question.number == number);
        if is_asked {
            stand.phase = Phase::Running;
            stand.answer = Some(is_yes);
            self.wake.notify_all();
        }
        is_asked
    }

    /// Stops it, waiting or running.
    pub fn cancel(&self) {
        let mut stand = self.stand.locked();
        stand.is_cancelled = true;
        if let Some(row) = &stand.row {
            row.cancel();
        }
        self.wake.notify_all();
    }

    /// Takes the row it waits under, unless it already runs.
    pub(super) fn wait_under(&self, row: Arc<Transfer>) {
        self.stand.locked().row.get_or_insert(row);
    }

    /// Its turn came, listed as `row`.
    pub(super) fn begin(&self, row: Arc<Transfer>) {
        let mut stand = self.stand.locked();
        if stand.is_cancelled {
            row.cancel();
        }
        // What it reads beforehand is for its first step.
        if let Some(first) = self.legs.iter().flatten().next() {
            row.begin_step(*first);
        }
        stand.is_running = true;
        stand.row = Some(row);
        stand.phase = Phase::Running;
    }

    /// Step `number`, from one, begins.
    pub(super) fn step(&self, number: usize) {
        let mut stand = self.stand.locked();
        stand.step = number;
        let leg = number.checked_sub(1).and_then(|at| *self.legs.get(at)?);
        if let (Some(row), Some(leg)) = (&stand.row, leg) {
            row.begin_step(leg);
        }
    }

    /// Asks and waits; none once `is_stopped` says so.
    pub(super) fn ask(&self, ask: Ask, is_stopped: impl Fn() -> bool) -> Option<bool> {
        let row = self.stand.locked().row.clone();
        let tell = |is_asking: bool| row.iter().for_each(|row| row.set_asking(is_asking));
        tell(true);
        let answer = self.wait(ask, is_stopped);
        tell(false);
        answer
    }

    fn wait(&self, ask: Ask, is_stopped: impl Fn() -> bool) -> Option<bool> {
        let mut stand = self.stand.locked();
        stand.asked += 1;
        stand.answer = None;
        stand.phase = Phase::Asking(Question { number: stand.asked, ask: Arc::new(ask) });
        loop {
            if is_stopped() {
                stand.phase = Phase::Running;
                return None;
            }
            if let Some(answer) = stand.answer.take() {
                return Some(answer);
            }
            stand = self.wake.wait_timeout_locked(stand, ANSWER_POLL);
        }
    }

    /// Ends it; the first end stays.
    pub(super) fn end(&self, ended: Result<()>) {
        let mut stand = self.stand.locked();
        if !matches!(stand.phase, Phase::Ended(_)) {
            stand.phase = Phase::Ended(ended);
        }
    }
}

/// Ends its run as cancelled if nothing else did.
pub(super) struct Ending(pub Arc<Follow>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.end(Err(Fault::cancelled()));
    }
}
