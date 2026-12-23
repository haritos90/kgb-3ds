//! The sheet before an added store is taken off.

use server::store::follow::Phase;
use server::store::sources::identity::StoreId;
use ui::Label;
use ui::model::{FactGroup, Line, Pair, Prompt, Tone};

use super::{Outcome, asking, confirm};
use crate::app::App;
use crate::language;
use crate::nav::fact_page::group;
use crate::nav::store::deeds::listed;
use crate::nav::store::work::Work;

pub struct Forget {
    id: StoreId,
    /// Its name, then its author and address.
    from: FactGroup,
    apps: Apps,
}

/// What the store's apps are at.
#[derive(PartialEq, Eq)]
struct Apps {
    /// Those installed whole, with their versions.
    whole: Vec<(String, String)>,
    /// Those whose installs go on, and end by themselves.
    running: Vec<String>,
    /// Those whose installs wait.
    waiting: Vec<String>,
}

impl Apps {
    fn of(id: StoreId, app: &App, work: &Work) -> Apps {
        let origin = id.origin();
        let whole = work.placed(&origin).filter(|trace| trace.partial.is_empty());
        let whole = whole.map(|trace| (trace.app.clone(), trace.version.clone())).collect();
        let mut apps = Apps { whole, running: Vec::new(), waiting: Vec::new() };
        for run in app.store_runs().into_iter().filter(|run| run.origin == origin) {
            match run.look().phase {
                Phase::Ended(_) => {}
                Phase::Waiting => apps.waiting.push(run.app.clone()),
                _ => apps.running.push(run.app.clone()),
            }
        }
        apps
    }

    /// Each app that stays, with its version unless it installs.
    fn stays(&self) -> Vec<Pair> {
        let is_running = |app: &String| self.running.contains(app);
        let whole = self.whole.iter().filter(|(app, _)| !is_running(app));
        let whole = whole.map(|(app, version)| Pair::new(app.clone(), version.clone()));
        let installing = |app: &String| Pair::new(app.clone(), language::string(Label::UpdateInstalling));
        self.running.iter().map(installing).chain(whole).collect()
    }
}

impl Forget {
    pub fn new(app: &App, work: &Work, id: StoreId, from: FactGroup) -> Forget {
        Forget { id, from, apps: Apps::of(id, app, work) }
    }

    /// Reads again what its apps do; true when it changed.
    pub(super) fn follow(&mut self, app: &App, work: &Work) -> bool {
        let apps = Apps::of(self.id, app, work);
        let is_changed = apps != self.apps;
        self.apps = apps;
        is_changed
    }

    /// Whether `id` is the store it asks about.
    pub(super) fn is_of(&self, id: StoreId) -> bool {
        self.id == id
    }

    pub(super) fn confirmed(&self) -> Outcome {
        Outcome::Forget(self.id)
    }

    #[optimize(size)]
    pub(super) fn prompt(&self) -> Prompt {
        let counted = |label: Label, count: usize, tone: Tone| {
            (count > 0).then(|| Line::alone(language::counted(label, count), tone))
        };
        let lines = [
            Some(Line::alone(language::text(Label::ForgetList), Tone::Plain)),
            counted(Label::ForgetInstalls, self.apps.waiting.len(), Tone::Warn),
            counted(Label::ForgetApps, self.apps.whole.len(), Tone::Plain),
        ];
        Prompt {
            lines: lines.into_iter().flatten().collect(),
            confirm: Some(confirm(Label::ButtonRemove)),
            is_dangerous: true,
            ..asking(language::text(Label::PromptForgetStore), &self.from.heading, Label::ButtonKeep)
        }
    }

    #[optimize(size)]
    pub(super) fn groups(&self) -> Vec<FactGroup> {
        let goes = listed(Label::JobQueued, self.apps.waiting.iter().cloned());
        vec![self.from.clone(), group(Label::GroupGoes, goes), group(Label::GroupStays, self.apps.stays())]
    }
}
