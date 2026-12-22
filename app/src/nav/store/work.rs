//! What the Store's sheets read, and what its note tells.

use std::sync::Arc;

use server::paths;
use server::store::homebrew::Apps;
use server::store::note::Origin;
use server::titles::found::{Installed, Proof};

use super::placing::{Leaves, Source, Trace};
use super::sheet::{Found, Kind, Sheet};
use crate::app::App;
use crate::nav::Lane;

#[derive(Default)]
pub struct Work {
    source: Option<Source>,
    /// The sheets opened so far; each reading names its own.
    sheets: u32,
    reads: Lane<(u32, Found)>,
    noting: Lane<Vec<Trace>>,
    traces: Vec<Trace>,
    /// When the note was last asked for, as jobs end.
    noted_at: Option<u32>,
    /// The apps as found, and as the note corrects them.
    corrected: Option<(Arc<Apps>, Arc<Apps>)>,
}

/// Whether an unfinished run alone placed what was `found`.
fn is_partial(traces: &[Trace], app: &str, found: &Installed) -> bool {
    let trace = traces.iter().find(|trace| trace.app == app && !trace.partial.is_empty());
    let is_own = |proof: &Proof| match proof {
        Proof::Path(path) | Proof::Scanned(path) => {
            trace.is_some_and(|trace| trace.partial.iter().any(|own| paths::is_same(own, path)))
        }
        Proof::Title(_) | Proof::Running => false,
    };
    !found.proofs.is_empty() && found.proofs.iter().all(is_own)
}

impl Work {
    fn source(&mut self, app: &App) -> Source {
        self.source.get_or_insert_with(|| Source::of(app)).clone()
    }

    /// Reads the note again after jobs that may write it.
    pub fn follow(&mut self, app: &App) {
        if let Some(traces) = self.noting.take()
            && traces != self.traces
        {
            (self.traces, self.corrected) = (traces, None);
        }
        let now = app.state.finished_stamp();
        if self.noted_at != Some(now) && self.noting.is_free() && !app.state.is_installing() {
            let source = self.source(app);
            if self.noting.start(app, move || source.traces()) {
                self.noted_at = Some(now);
            }
        }
    }

    /// `apps`, less those only a stopped run left files of.
    pub fn correct(&mut self, apps: &Arc<Apps>) -> Arc<Apps> {
        if self.traces.iter().all(|trace| trace.partial.is_empty()) {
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

    /// Whether the Store placed files of `app`.
    pub fn is_placed(&self, app: &str) -> bool {
        self.traces.iter().any(|trace| trace.app == app)
    }

    pub fn sheet(&mut self, kind: Kind) -> Box<Sheet> {
        self.sheets = self.sheets.wrapping_add(1);
        Sheet::new(self.sheets, kind)
    }

    /// Reads what `sheet` waits for; true when it came.
    pub fn serve(&mut self, app: &App, sheet: &mut Sheet) -> bool {
        let found = self.reads.take().filter(|(number, _)| *number == sheet.number);
        let has_come = found.is_some();
        if let Some((_, found)) = found {
            sheet.show(found);
        }
        if let Some(need) = sheet.need()
            && self.reads.is_free()
        {
            let (source, number) = (self.source(app), sheet.number);
            self.reads.start(app, move || (number, source.read(need)));
        }
        has_come
    }

    pub fn remove(&mut self, app: &App, leaves: Box<Leaves>) {
        self.source(app).start_removal(app, leaves);
    }
}

/// Whether a run of the signed list's `name` goes on.
pub fn is_under_way(app: &App, name: &str) -> bool {
    app.store_runs().iter().any(|run| run.origin == Origin::Table && run.app == name && !run.is_ended())
}
