//! The sheet before a script runs: which, and what follows.

use server::failure::Fault;
use server::store::Standing;
use server::store::note::Origin;
use ui::Label;
use ui::model::{Choice, FactGroup, Line, PICK_KEY, Prompt, Tone};
use ui::screens;

use super::{Need, Outcome, Reading, asking, confirm, failed, of_store, unread};
use crate::language;
use crate::nav::Keys;
use crate::nav::fact_page::{fact, group, toned_group};
use crate::nav::store::card::known;
use crate::nav::store::deeds;
use crate::nav::store::orders::{Offer, Offered, Shared, Wanted};

/// An app of any store, and its chosen script.
pub struct Run {
    wanted: Wanted,
    /// Asked with the question, above what the script does.
    extra: Option<Line>,
    offer: Reading<Offer>,
    pub(super) row: usize,
}

/// The hosts a script downloads from, as many as fit.
fn hosts(offered: &Offered) -> Option<Line> {
    let hosts: Vec<&str> = offered.hosts.iter().map(String::as_str).collect();
    let line = || screens::naming(Label::PlanHosts, &hosts, hosts.len(), language::locale());
    (!hosts.is_empty()).then(|| Line::alone(line(), Tone::Muted))
}

/// One script's facts: what it does, or why not.
#[optimize(size)]
fn script_groups(offered: &Offered, is_added: bool) -> Vec<FactGroup> {
    if let Err(fault) = &offered.script.plan {
        return vec![super::refusal(fault)];
    }
    let changes = deeds::changes(offered);
    let hosts = deeds::listed(Label::FactHosts, offered.hosts.iter().cloned());
    // During a signed store's run its own question names them.
    let shared = offered.shares_with.as_ref().filter(|_| is_added).map(|Shared { app, path }| {
        let other = if path.is_empty() { app.clone() } else { format!("{app} · {path}") };
        fact(Label::GroupApp, other)
    });
    let others = shared.into_iter().chain(hosts).map(|fact| (fact, Tone::Plain));
    vec![toned_group(Label::GroupPlan, deeds::facts(&changes).into_iter().chain(others).collect())]
}

impl Run {
    pub fn new(wanted: Wanted, extra: Option<Line>) -> Run {
        Run { wanted, extra, offer: Reading::Waiting, row: 0 }
    }

    pub(super) fn origin(&self) -> &Origin {
        &self.wanted.origin
    }

    pub(super) fn need(&self) -> Option<Need> {
        matches!(self.offer, Reading::Waiting).then(|| Need::Offer(Box::new(self.wanted.clone())))
    }

    pub(super) fn show(&mut self, offer: Result<Offer, Fault>) {
        self.row = offer.as_ref().map_or(0, Offer::first);
        self.offer = Reading::of(offer);
    }

    /// Takes the app as `listed` finds it; false once gone.
    pub(super) fn relist(&mut self, listed: impl Fn(&Wanted) -> Option<Wanted>) -> bool {
        let Some(wanted) = listed(&self.wanted) else { return false };
        self.wanted = wanted;
        true
    }

    fn scripts(&self) -> &[Offered] {
        if let Reading::Read(offer) = &self.offer { &offer.scripts } else { &[] }
    }

    fn chosen(&self) -> Option<&Offered> {
        self.scripts().get(self.row)
    }

    pub(super) fn has_rows(&self) -> bool {
        self.scripts().len() > 1
    }

    /// Whether the chosen script changes more than the app's files.
    pub(super) fn is_for_console(&self) -> bool {
        self.chosen().is_some_and(|offered| offered.plan().is_some() && !offered.is_plain())
    }

    /// Up, Down and taps choose; true when the script changed.
    #[optimize(size)]
    pub(super) fn steer(&mut self, keys: &Keys) -> bool {
        let total = self.scripts().len();
        if total == 0 {
            return false;
        }
        let stepped = (self.row as i32 + keys.up_down).rem_euclid(total as i32) as usize;
        let row = keys.row.filter(|row| *row < total).unwrap_or(stepped);
        std::mem::replace(&mut self.row, row) != row
    }

    #[optimize(size)]
    pub(super) fn confirmed(&mut self) -> Outcome {
        if matches!(self.offer, Reading::Failed(_)) {
            self.offer = Reading::Waiting;
            return Outcome::Again;
        }
        let order = self.chosen().and_then(|offered| offered.order(&self.wanted));
        order.map_or(Outcome::Stay, |order| Outcome::Install(vec![order]))
    }

    /// Such as "Lantern Sync 1.0 → 1.2".
    #[optimize(size)]
    fn name(&self) -> String {
        let Wanted { app, latest: version, installed, standing, .. } = &self.wanted;
        let is_other = matches!(standing, Standing::Update | Standing::Ahead);
        let versions = if is_other && !installed.is_empty() {
            language::fill(Label::JobVersionChange, &[installed, version])
        } else {
            version.clone()
        };
        if versions.is_empty() { app.clone() } else { format!("{app} {versions}") }
    }

    /// Whose app it touches, and where its updates come from.
    #[optimize(size)]
    fn origins(&self, offered: &Offered) -> (Vec<Line>, Option<Line>) {
        let Wanted { store, twin, standing, .. } = &self.wanted;
        if store.is_empty() || offered.plan().is_none() {
            return (Vec::new(), None);
        }
        let line = |label, name: &str, tone| Line::alone(language::fill(label, &[name]), tone);
        let copied = (!twin.is_empty()).then(|| line(Label::PlanTwin, twin, Tone::Warn));
        let shared = offered.shares_with.as_ref().filter(|other| other.app != *twin);
        let shared = shared.map(|other| line(Label::ValueSharesWith, &other.app, Tone::Warn));
        let is_first = !matches!(standing, Standing::Installed | Standing::Ahead | Standing::Update);
        let from = is_first.then(|| line(Label::PlanUpdatesFrom, store, Tone::Plain));
        (copied.into_iter().chain(shared).collect(), from)
    }

    /// Under the rows: warnings, the extra question, what is done.
    #[optimize(size)]
    fn lines(&self, offered: &Offered) -> Vec<Line> {
        let (warnings, done): (Vec<Line>, Vec<Line>) = match &offered.script.plan {
            Err(fault) => (Vec::new(), failed(fault)),
            Ok(_) => {
                let done = deeds::lines(&deeds::changes(offered)).into_iter().chain(hosts(offered));
                done.partition(|line| matches!(line.tone, Tone::Bad | Tone::Warn))
            }
        };
        let (others, from) = self.origins(offered);
        let all = others.into_iter().chain(warnings).chain(self.extra.clone());
        let mut all: Vec<Line> = all.chain(from).chain(done).collect();
        let fitted = |all: &[Line]| screens::pick_lines(self.scripts().len(), all.to_vec(), language::current());
        if offered.plan().is_none() && fitted(&all) != all {
            // The page above gives the advice too.
            all.pop();
        }
        fitted(&all)
    }

    #[optimize(size)]
    pub(super) fn prompt(&self) -> Prompt {
        let (title, button) = match self.wanted.standing {
            Standing::Absent | Standing::New | Standing::Unknown => (Label::PromptInstallOne, Label::ButtonInstall),
            Standing::Installed | Standing::Ahead => (Label::PromptInstallAgain, Label::ButtonInstall),
            Standing::Update => (Label::PromptUpdateOne, Label::ButtonUpdate),
        };
        let asked = asking(language::text(title), &self.name(), Label::ButtonCancel);
        if !matches!(self.offer, Reading::Read(_)) {
            return unread(asked, &self.offer);
        }
        let Some(chosen) = self.chosen() else {
            let none = Line::new(language::string(Label::ValueNotOffered), Tone::Muted);
            return Prompt { lines: vec![none], ..asked };
        };
        let choice = |(at, offered): (usize, &Offered)| {
            let is_open = offered.plan().is_some();
            let size = offered.script.size.clone().unwrap_or_default();
            Choice {
                label: offered.script.name.clone(),
                value: if is_open { size } else { language::string(Label::ValueNotOffered) },
                tone: Tone::Plain,
                is_on: at == self.row,
                is_enabled: is_open,
                key: Some(PICK_KEY),
            }
        };
        Prompt {
            choices: self.scripts().iter().enumerate().map(choice).collect(),
            lines: self.lines(chosen),
            cursor: self.row,
            confirm: chosen.plan().map(|_| confirm(button)),
            ..asked
        }
    }

    #[optimize(size)]
    pub(super) fn groups(&self) -> Vec<FactGroup> {
        let Wanted { app, latest: version, installed, store, twin, .. } = &self.wanted;
        let twin = (!twin.is_empty()).then(|| fact(Label::FactTwin, twin.as_str()));
        let here = (!installed.is_empty()).then(|| fact(Label::ReleaseInstalled, installed.as_str()));
        let chosen = self.chosen();
        let script = chosen.map(|offered| fact(Label::FactDownload, offered.script.name.as_str()));
        let size = chosen.and_then(|offered| offered.script.size.as_deref()).map(|size| fact(Label::FactSize, size));
        let unstable = |build: &str| fact(Label::FactBuild, language::fill(Label::ValueUnstable, &[build]));
        let build = chosen.and_then(|offered| offered.script.build.as_deref()).map(unstable);
        let about = [known(Label::GroupApp, app), known(Label::ReleaseLatest, version)];
        let about = about.into_iter().chain(here).chain(twin).chain(script).chain(size).chain(build).collect();
        let before = if let Reading::Read(offer) = &self.offer { offer.before.as_deref() } else { None };
        let paragraphs = before.into_iter().flat_map(str::lines).filter(|line| !line.trim().is_empty());
        let note = deeds::listed(Label::FactNote, paragraphs.map(Into::into));
        let is_added = !store.is_empty();
        let done = chosen.map_or_default(|offered| script_groups(offered, is_added));
        [of_store(store, about)].into_iter().chain(done).chain([group(Label::GroupBefore, note)]).collect()
    }
}
