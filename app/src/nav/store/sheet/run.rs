//! The sheet before a script runs: which, and what follows.

use server::failure::Fault;
use server::store::Standing;
use server::store::note::Origin;
use server::store::script::Question;
use ui::Label;
use ui::model::{Command, FactGroup, Key, Line, Pair, Prompt, Tone};
use ui::screens;

use super::asked::{asked_before, facts_before};
use super::rows::{Rows, Steered};
use super::{Need, Outcome, Reading, asking, confirm, failed, of_store, unread};
use crate::language;
use crate::nav::Keys;
use crate::nav::fact_page::{fact, group, toned_group};
use crate::nav::store::card::{installed as installed_fact, known};
use crate::nav::store::deeds;
use crate::nav::store::orders::{Offer, Offered, Placing, Shared, Wanted};

/// Leaves a script's question, and installs nothing.
pub(super) const LEAVE_KEY: Key = Key::X;

/// An app of any store, and its chosen scripts.
pub struct Run {
    wanted: Wanted,
    /// Asked with the question, above what the script does.
    extra: Option<Line>,
    offer: Reading<Offer>,
    rows: Rows,
    /// Each chosen script's answers so far, once confirmed.
    answers: Option<Vec<Vec<bool>>>,
}

/// The hosts that `chosen` download from, each once.
fn hosts<'a>(chosen: &[&'a Offered]) -> Vec<&'a str> {
    let mut hosts: Vec<&str> = Vec::new();
    for host in chosen.iter().flat_map(|offered| &offered.hosts) {
        if !hosts.contains(&host.as_str()) {
            hosts.push(host);
        }
    }
    hosts
}

/// What the `chosen` scripts do, or why they cannot.
#[optimize(size)]
fn script_groups(chosen: &[&Offered], is_added: bool) -> Vec<FactGroup> {
    let refused = chosen.iter().filter_map(|offered| offered.script.plan.as_ref().err()).map(super::refusal);
    let refused: Vec<FactGroup> = refused.collect();
    if !refused.is_empty() || chosen.is_empty() {
        return refused;
    }
    let hosts = deeds::listed(Label::FactHosts, hosts(chosen).into_iter().map(Into::into));
    // During a signed store's run its own question names them.
    let shared = chosen.iter().filter_map(|offered| offered.shares_with.as_ref()).filter(|_| is_added);
    let shared = shared.map(|Shared { app, path }| {
        let other = if path.is_empty() { app.clone() } else { format!("{app} · {path}") };
        fact(Label::GroupApp, other)
    });
    let others = shared.chain(hosts).map(|fact| (fact, Tone::Plain));
    let mut changes = deeds::all_changes(chosen);
    changes.retain(|change| !change.deed.is_unplaced());
    vec![toned_group(Label::GroupPlan, deeds::facts(&changes).into_iter().chain(others).collect())]
}

/// Each chosen script's name and download size.
#[optimize(size)]
fn downloads(chosen: &[&Offered]) -> Vec<Pair> {
    if let [only] = chosen {
        let size = only.script.size.as_deref().map(|size| fact(Label::FactSize, size));
        return [fact(Label::FactDownload, only.script.name.as_str())].into_iter().chain(size).collect();
    }
    let named = |offered: &&Offered| match &offered.script.size {
        Some(size) => format!("{} · {size}", offered.script.name),
        None => offered.script.name.clone(),
    };
    deeds::listed(Label::FactDownload, chosen.iter().map(named))
}

impl Run {
    pub fn new(wanted: Wanted, extra: Option<Line>) -> Run {
        Run { wanted, extra, offer: Reading::Waiting, rows: Rows::default(), answers: None }
    }

    pub(super) fn origin(&self) -> &Origin {
        &self.wanted.origin
    }

    pub(super) fn need(&self) -> Option<Need> {
        matches!(self.offer, Reading::Waiting).then(|| Need::Offer(Box::new(self.wanted.clone())))
    }

    pub(super) fn show(&mut self, offer: Result<Offer, Fault>) {
        let is_installed = matches!(self.wanted.standing, Standing::Installed | Standing::Ahead | Standing::Update);
        self.rows = offer.as_ref().map_or_default(|offer| Rows::of(offer, is_installed));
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

    /// The scripts to run, one after another.
    fn chosen(&self) -> Vec<&Offered> {
        self.rows.chosen().map(|at| &self.scripts()[at]).collect()
    }

    pub(super) fn has_rows(&self) -> bool {
        self.rows.len() > 1 && !self.is_asking()
    }

    /// The row the pad is on.
    pub(super) fn row(&self) -> usize {
        if self.is_asking() { 0 } else { self.rows.at }
    }

    /// Whether a chosen script changes more than the app's files.
    pub(super) fn is_for_console(&self) -> bool {
        self.rows.chosen().any(|at| {
            let offered = &self.scripts()[at];
            offered.plan().is_some() && !offered.is_plain()
        })
    }

    /// Moves among the rows, which a store's question lacks.
    pub(super) fn steer(&mut self, keys: &Keys) -> Steered {
        if self.is_asking() { Steered::Nothing } else { self.rows.steer(keys) }
    }

    /// Whether the scripts' own questions are asked now.
    pub(super) fn is_asking(&self) -> bool {
        self.answers.is_some()
    }

    /// The first unanswered question, and which chosen script asks it.
    fn question(&self) -> Option<(usize, &Offered, Question<'_>)> {
        let given = self.answers.iter().flatten();
        let mut scripts = self.chosen().into_iter().zip(given).enumerate();
        scripts.find_map(|(at, (offered, given))| Some((at, offered, offered.plan()?.question(given)?)))
    }

    /// Answers the question that is open.
    pub(super) fn answer(&mut self, is_yes: bool) -> Outcome {
        let at = self.question().map(|(at, ..)| at);
        if let Some((at, answers)) = at.zip(self.answers.as_mut()) {
            answers[at].push(is_yes);
        }
        self.go_on()
    }

    /// Asks the next question; installs once all are answered.
    #[optimize(size)]
    fn go_on(&self) -> Outcome {
        if self.question().is_some() {
            return Outcome::Moved;
        }
        let given = self.chosen().into_iter().zip(self.answers.iter().flatten());
        let placings = given.filter_map(|(offered, given)| offered.order(&self.wanted, given));
        // A No may leave a script nothing to do.
        let placings: Vec<Placing> = placings.filter(|placing| !placing.order.plan.steps.is_empty()).collect();
        if placings.is_empty() { Outcome::Nothing } else { Outcome::Install(placings) }
    }

    #[optimize(size)]
    pub(super) fn confirmed(&mut self) -> Outcome {
        if matches!(self.offer, Reading::Failed(_)) {
            self.offer = Reading::Waiting;
            return Outcome::Again;
        }
        if self.is_asking() {
            return self.answer(true);
        }
        if !self.rows.is_complete() {
            return Outcome::Stay;
        }
        self.answers = Some(vec![Vec::new(); self.rows.chosen().count()]);
        self.go_on()
    }

    /// Whether the app stays as is, and add-ons join.
    fn is_adding(&self) -> bool {
        !self.rows.is_empty() && self.rows.has_no_main()
    }

    /// Such as "Lantern Sync 1.0 → 1.2"; no recorded version.
    #[optimize(size)]
    fn name(&self) -> String {
        let Wanted { app, latest: version, installed, is_recorded, standing, .. } = &self.wanted;
        if self.is_adding() {
            return app.clone();
        }
        let is_other = matches!(standing, Standing::Update | Standing::Ahead);
        let versions = if is_other && !is_recorded && !installed.is_empty() {
            language::fill(Label::JobVersionChange, &[installed, version])
        } else {
            version.clone()
        };
        if versions.is_empty() { app.clone() } else { format!("{app} {versions}") }
    }

    /// Whose app it touches, and where its updates come from.
    #[optimize(size)]
    fn origins(&self, chosen: &[&Offered]) -> (Vec<Line>, Option<Line>) {
        let Wanted { store, twin, standing, .. } = &self.wanted;
        if store.is_empty() || chosen.iter().any(|offered| offered.plan().is_none()) {
            return (Vec::new(), None);
        }
        let line = |label, name: &str, tone| Line::alone(language::fill(label, &[name]), tone);
        let copied = (!twin.is_empty()).then(|| line(Label::PlanTwin, twin, Tone::Warn));
        let mut shared: Vec<&str> = Vec::new();
        for Shared { app, .. } in chosen.iter().filter_map(|offered| offered.shares_with.as_ref()) {
            if app != twin && !shared.contains(&app.as_str()) {
                shared.push(app);
            }
        }
        let shared = shared.into_iter().map(|app| line(Label::ValueSharesWith, app, Tone::Warn));
        let is_first = !matches!(standing, Standing::Installed | Standing::Ahead | Standing::Update);
        let from = is_first.then(|| line(Label::PlanUpdatesFrom, store, Tone::Plain));
        (copied.into_iter().chain(shared).collect(), from)
    }

    /// Under the rows: warnings, the extra question, what is done.
    #[optimize(size)]
    fn lines(&self, chosen: &[&Offered]) -> Vec<Line> {
        let fault = chosen.iter().find_map(|offered| offered.script.plan.as_ref().err());
        let (warnings, done): (Vec<Line>, Vec<Line>) = if let Some(fault) = fault {
            (Vec::new(), failed(fault))
        } else {
            let hosts = hosts(chosen);
            let from = || screens::naming(Label::PlanHosts, &hosts, hosts.len(), language::locale());
            let from = (!hosts.is_empty()).then(|| Line::alone(from(), Tone::Muted));
            let done = deeds::lines(&deeds::all_changes(chosen)).into_iter().chain(from);
            done.partition(|line| line.is_bound || matches!(line.tone, Tone::Bad | Tone::Warn))
        };
        let (others, from) = self.origins(chosen);
        let all = others.into_iter().chain(warnings).chain(self.extra.clone());
        let mut all: Vec<Line> = all.chain(from).chain(done).collect();
        let fitted = |all: &[Line]| screens::pick_lines(self.rows.len(), all.to_vec(), language::current());
        if fault.is_some() && fitted(&all) != all {
            // The page above gives the advice too.
            all.pop();
        }
        fitted(&all)
    }

    /// A script's own question; B is No, X leaves.
    #[optimize(size)]
    fn asked(&self) -> Option<Prompt> {
        let (_, offered, question) = self.question()?;
        let about = if self.rows.chosen().count() == 1 { self.name() } else { offered.script.name.clone() };
        let cancel = Command::new(LEAVE_KEY, language::string(Label::ButtonCancel));
        Some(Prompt { alternative: Some(cancel), ..asked_before(&question, &about) })
    }

    #[optimize(size)]
    pub(super) fn prompt(&self) -> Prompt {
        if let Some(asked) = self.asked() {
            return asked;
        }
        let (title, button) = match self.wanted.standing {
            _ if self.is_adding() => (Label::PromptInstallAddOns, Label::ButtonInstall),
            Standing::Absent | Standing::New | Standing::Unknown => (Label::PromptInstallOne, Label::ButtonInstall),
            Standing::Installed | Standing::Ahead => (Label::PromptInstallAgain, Label::ButtonInstall),
            Standing::Update => (Label::PromptUpdateOne, Label::ButtonUpdate),
        };
        let asked = asking(language::text(title), &self.name(), Label::ButtonCancel);
        if !matches!(self.offer, Reading::Read(_)) {
            return unread(asked, &self.offer);
        }
        if self.rows.is_empty() {
            let none = Line::new(language::string(Label::ValueNotOffered), Tone::Muted);
            return Prompt { lines: vec![none], ..asked };
        }
        let chosen = self.chosen();
        let replaces = chosen.iter().any(|offered| !offered.agreed.folders.is_empty());
        Prompt {
            choices: self.rows.choices(self.scripts()),
            lines: self.lines(&chosen),
            cursor: self.rows.at,
            confirm: self.rows.is_complete().then(|| confirm(if replaces { Label::ButtonReplace } else { button })),
            ..asked
        }
    }

    #[optimize(size)]
    pub(super) fn groups(&self) -> Vec<FactGroup> {
        if let Some((_, offered, question)) = self.question() {
            let about = [fact(Label::GroupApp, self.name()), fact(Label::FactDownload, offered.script.name.as_str())];
            return vec![of_store(&self.wanted.store, about.into()), facts_before(&question)];
        }
        let Wanted { app, latest: version, installed, is_recorded, store, twin, .. } = &self.wanted;
        let twin = (!twin.is_empty()).then(|| fact(Label::FactTwin, twin.as_str()));
        let here = installed_fact(installed, *is_recorded);
        let chosen = self.chosen();
        let unstable = |build: &str| fact(Label::FactBuild, language::fill(Label::ValueUnstable, &[build]));
        let build = chosen.iter().find_map(|offered| offered.script.build.as_deref()).map(unstable);
        let about = [known(Label::GroupApp, app), known(Label::ReleaseLatest, version)];
        let about = about.into_iter().chain(here).chain(twin).chain(downloads(&chosen)).chain(build).collect();
        let before = if let Reading::Read(offer) = &self.offer { offer.before.as_deref() } else { None };
        let paragraphs = before.into_iter().flat_map(str::lines).filter(|line| !line.trim().is_empty());
        let note = deeds::listed(Label::FactNote, paragraphs.map(Into::into));
        let done = script_groups(&chosen, !store.is_empty());
        // The pad may rest on a script nobody can choose.
        let refused = self.rows.refused().and_then(|at| self.scripts()[at].script.plan.as_ref().err());
        let done = deeds::unplaced_group(&chosen, app).into_iter().chain(done).chain(refused.map(super::refusal));
        [of_store(store, about)].into_iter().chain(done).chain([group(Label::GroupBefore, note)]).collect()
    }
}
