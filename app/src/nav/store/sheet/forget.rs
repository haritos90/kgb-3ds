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

pub struct Forget {
    id: StoreId,
    /// Its name, then its author and address.
    from: FactGroup,
    /// Apps from it on the card, with their versions.
    stays: Vec<(String, String)>,
    /// Apps whose installs wait.
    waiting: Vec<String>,
}

/// The apps of `id` whose installs wait.
fn waiting(app: &App, id: StoreId) -> Vec<String> {
    let runs = app.store_runs().into_iter().filter(|run| run.origin == id.origin());
    runs.filter(|run| matches!(run.look().phase, Phase::Waiting)).map(|run| run.app.clone()).collect()
}

impl Forget {
    pub fn new(app: &App, id: StoreId, from: FactGroup, stays: Vec<(String, String)>) -> Forget {
        Forget { id, from, stays, waiting: waiting(app, id) }
    }

    /// Reads again which installs wait; true when they changed.
    pub(super) fn follow(&mut self, app: &App) -> bool {
        let waiting = waiting(app, self.id);
        std::mem::replace(&mut self.waiting, waiting.clone()) != waiting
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
            counted(Label::ForgetInstalls, self.waiting.len(), Tone::Warn),
            counted(Label::ForgetApps, self.stays.len(), Tone::Plain),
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
        let goes = listed(Label::JobQueued, self.waiting.iter().cloned());
        let stays = self.stays.iter().map(|(app, version)| Pair::new(app.clone(), version.clone())).collect();
        vec![self.from.clone(), group(Label::GroupGoes, goes), group(Label::GroupStays, stays)]
    }
}
