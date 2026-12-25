//! What the Store's sheets read and start, and its note.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::paths;
use server::state::Announced;
use server::store::Order;
use server::store::follow::Follow;
use server::store::homebrew::Apps;
use server::store::note::Origin;
use server::store::words::named;
use server::titles::found::{Installed, Proof};
use ui::model::Line;

use super::orders::{self, Leaves, Placing, Task, Trace};
use super::placing::Source;
use super::sheet::{Found, Kind, Need, Sheet};
use crate::app::App;
use crate::nav::{Lane, jobs};

/// Readings at once; a closed one may still wait.
pub const MOST_READINGS: usize = 3;

/// The reading of one sheet, which stops when dropped.
struct Reading {
    /// The sheet's own number.
    number: u32,
    lane: Lane<Found>,
    is_closed: Arc<AtomicBool>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.is_closed.store(true, Ordering::Release);
    }
}

/// The app and script of a run.
#[derive(Clone, PartialEq, Eq)]
struct Named {
    origin: Origin,
    app: String,
    script: String,
}

impl Named {
    fn is_of(&self, origin: &Origin, app: &str, script: &str) -> bool {
        self.origin == *origin && self.app == app && self.script == script
    }
}

#[derive(Default)]
pub struct Work {
    /// The sheets opened so far; each reading names its own.
    sheets: u32,
    reading: Option<Reading>,
    /// Shared with every reading that has not ended.
    readers: Arc<()>,
    /// The note's traces, and tasks that were over before.
    noting: Lane<(Vec<Arc<Task>>, Vec<Trace>)>,
    traces: Vec<Trace>,
    /// Moves with the traces.
    turn: u32,
    /// When the note was last asked for, as jobs end.
    noted_at: Option<u32>,
    /// Work begun here, until the note was read after it.
    tasks: Vec<Arc<Task>>,
    /// The rows of installs no worker has queued yet.
    announced: Vec<(Arc<Task>, Announced)>,
    /// The runs under way, while any job is listed.
    runs: Vec<Arc<Follow>>,
    /// Each app's last run whose questions a page may answer.
    plain: Vec<Named>,
    /// The apps as found, and as the note corrects them.
    corrected: Option<(Arc<Apps>, Arc<Apps>)>,
    /// The apps as the list has them.
    apps: Option<Arc<Apps>>,
}

/// Whether the signed store's unfinished run alone placed `found`.
#[optimize(size)]
fn is_partial(traces: &[Trace], app: &str, found: &Installed) -> bool {
    let is_of = |trace: &&Trace| trace.origin.is_signed() && trace.app == app && !trace.partial.is_empty();
    let trace = traces.iter().find(is_of);
    let is_own = |proof: &Proof| match proof {
        Proof::Path(path) | Proof::Scanned(path) => {
            trace.is_some_and(|trace| trace.partial.iter().any(|own| paths::is_same(own, path)))
        }
        Proof::Title(_) | Proof::Running => false,
    };
    !found.proofs.is_empty() && found.proofs.iter().all(is_own)
}

impl Work {
    /// Reads the runs; an install queued by now has one.
    pub fn follow_runs(&mut self, app: &App) {
        self.announced.retain(|(task, _)| !task.is_over());
        self.runs = if app.state.transfer_count() == 0 { Vec::new() } else { app.store_runs() };
        self.runs.retain(|run| !run.is_ended());
    }

    /// Whether no install or run is under way.
    pub fn is_idle(&self) -> bool {
        self.announced.is_empty() && self.runs.is_empty()
    }

    /// What the first run of `origin`'s `app` does now.
    pub fn doing(&self, origin: &Origin, app: &str) -> Option<Line> {
        let is_its = |run: &&Arc<Follow>| run.origin == *origin && run.app == app && !run.is_ended();
        if let Some(run) = self.runs.iter().find(is_its) {
            return Some(jobs::doing(run.row().as_deref()));
        }
        let mut announced = self.announced.iter().map(|(task, _)| task);
        announced.any(|task| task.origin == *origin && task.app == app).then(|| jobs::doing(None))
    }

    /// The signed table's apps under way, and what each does.
    pub fn of_table(&self) -> Vec<(String, Line)> {
        let runs = self.runs.iter().map(|run| (&run.origin, &run.app));
        let all = runs.chain(self.announced.iter().map(|(task, _)| (&task.origin, &task.app)));
        let signed = all.filter(|(origin, _)| origin.is_signed());
        signed.filter_map(|(origin, app)| Some((app.clone(), self.doing(origin, app)?))).collect()
    }

    /// Reads the note again after work that may write it.
    #[optimize(size)]
    pub fn follow(&mut self, app: &App) {
        self.follow_runs(app);
        if let Some((over, traces)) = self.noting.take() {
            self.tasks.retain(|task| !over.iter().any(|one| Arc::ptr_eq(one, task)));
            if traces != self.traces {
                (self.traces, self.corrected, self.turn) = (traces, None, self.turn.wrapping_add(1));
            }
        }
        let now = app.state.finished_stamp();
        let over: Vec<Arc<Task>> = self.tasks.iter().filter(|task| task.is_over()).cloned().collect();
        let is_due = !over.is_empty() || (self.noted_at != Some(now) && !app.state.is_installing());
        if is_due && self.noting.is_free() {
            let source = orders::source(app, Arc::default());
            if self.noting.start(app, move || (over, source.traces())) {
                self.noted_at = Some(now);
            }
        }
    }

    /// `apps`, less those only a stopped run left files of.
    #[optimize(size)]
    pub fn correct(&mut self, apps: &Arc<Apps>) -> Arc<Apps> {
        let corrected = self.corrected(apps);
        self.apps = Some(corrected.clone());
        corrected
    }

    fn corrected(&mut self, apps: &Arc<Apps>) -> Arc<Apps> {
        if self.traces.iter().all(|trace| trace.partial.is_empty() || !trace.origin.is_signed()) {
            return apps.clone();
        }
        if let Some((found, corrected)) = &self.corrected
            && Arc::ptr_eq(found, apps)
        {
            return corrected.clone();
        }
        let corrected = Arc::new(apps.without(|app, found| is_partial(&self.traces, app, found)));
        self.corrected = Some((apps.clone(), corrected.clone()));
        corrected
    }

    /// Moves with what the note tells.
    pub fn turn(&self) -> u32 {
        self.turn
    }

    /// What runs of `origin` left on the card.
    pub fn placed(&self, origin: &Origin) -> impl Iterator<Item = &Trace> {
        self.traces.iter().filter(move |trace| trace.origin == *origin)
    }

    /// Whether the Store placed files of `origin`'s `app`.
    pub fn is_placed(&self, origin: &Origin, app: &str) -> bool {
        self.placed(origin).any(|trace| trace.app == app)
    }

    /// Tells the apps that a run or removal works on.
    pub fn under_way(&self, app: &App) -> impl Fn(&Origin, &str) -> bool {
        let runs: Vec<Arc<Follow>> = app.store_runs().into_iter().filter(|run| !run.is_ended()).collect();
        move |origin, name| {
            self.tasks.iter().any(|task| task.origin == *origin && task.app == name)
                || runs.iter().any(|run| run.origin == *origin && run.app == name)
        }
    }

    pub fn sheet(&mut self, kind: Kind) -> Box<Sheet> {
        self.sheets = self.sheets.wrapping_add(1);
        Sheet::new(self.sheets, kind)
    }

    /// Reads what `sheet` waits for; true when it came.
    #[optimize(size)]
    pub fn serve(&mut self, app: &App, sheet: &mut Sheet) -> bool {
        // An earlier sheet's reading is wanted no more.
        self.reading.take_if(|reading| reading.number != sheet.number);
        let found = self.reading.as_ref().and_then(|reading| reading.lane.take());
        let has_come = found.is_some();
        if let Some(found) = found {
            sheet.show(found);
            self.reading = None;
        }
        if let Some(need) = sheet.need()
            && self.reading.is_none()
            && self.readings() < MOST_READINGS
        {
            self.reading = self.read(app, sheet.number, need);
        }
        has_come
    }

    /// Readings that go on, those of closed sheets too.
    pub fn readings(&self) -> usize {
        Arc::strong_count(&self.readers) - 1
    }

    /// Starts reading `need`; none without a thread.
    #[optimize(size)]
    fn read(&self, app: &App, number: u32, need: Need) -> Option<Reading> {
        let reader = self.readers.clone();
        let is_closed = Arc::<AtomicBool>::default();
        let source = Source { apps: self.apps.clone(), ..orders::source(app, is_closed.clone()) };
        let reading = Reading { number, lane: Lane::default(), is_closed };
        let read = move || {
            let found = source.read(need);
            drop(reader);
            found
        };
        reading.lane.start(app, read).then_some(reading)
    }

    /// Stops the reading of a sheet that closed.
    pub fn close(&mut self) {
        self.reading = None;
    }

    /// Queues `placings`, and notes whose questions a page may answer.
    #[optimize(size)]
    pub fn install(&mut self, app: &App, placings: Vec<Placing>) {
        let mut wanted: Vec<Order> = Vec::new();
        for Placing { order, is_plain } in placings {
            self.plain.retain(|run| !run.is_of(&order.origin, &order.app, &order.script));
            if is_plain {
                let (origin, app, script) = (order.origin.clone(), order.app.clone(), order.script.clone());
                self.plain.push(Named { origin, app, script });
            }
            wanted.push(order);
        }
        // Listed now: a worker reads the card before it queues.
        let rows: Vec<Announced> = wanted.iter().map(|order| app.state.announce(&named(&order.app))).collect();
        let tasks = orders::install(app, wanted);
        self.announced.extend(tasks.iter().cloned().zip(rows));
        self.tasks.extend(tasks);
    }

    /// Whether `run` changes nothing but its app's own files.
    pub fn is_plain(&self, run: &Follow) -> bool {
        self.plain.iter().any(|own| own.is_of(&run.origin, &run.app, &run.script))
    }

    pub fn remove(&mut self, app: &App, leaves: Box<Leaves>) {
        let source = orders::source(app, Arc::default());
        self.tasks.push(orders::remove(app, source, leaves));
    }
}
