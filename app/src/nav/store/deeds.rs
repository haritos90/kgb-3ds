//! What a script does, in lines and in facts.

use server::paths::{self, name};
use server::store::place;
use server::store::script::{Effect, Plan, Step};
use ui::Label;
use ui::model::{Line, Pair, Tone};
use ui::screens;

use super::placing::Offered;
use crate::language;
use crate::nav::fact_page::fact;

/// One kind of change; those that cost most come first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Deed {
    /// Changes what the console starts from.
    Start,
    /// Changes a file of the console's own software.
    System,
    Replaces,
    Deletes,
    Removes,
    Installs,
    Writes,
    Unpacks,
    Moves,
}

const DEEDS: [Deed; 9] = [
    Deed::Start,
    Deed::System,
    Deed::Replaces,
    Deed::Deletes,
    Deed::Removes,
    Deed::Installs,
    Deed::Writes,
    Deed::Unpacks,
    Deed::Moves,
];

impl Deed {
    fn line(self) -> Label {
        match self {
            Deed::Start => Label::PlanStartFiles,
            Deed::System => Label::PlanSystemFiles,
            Deed::Replaces => Label::PlanReplaces,
            Deed::Deletes => Label::PlanDeletes,
            Deed::Removes => Label::PlanRemoves,
            Deed::Installs => Label::PlanInstalls,
            Deed::Writes => Label::PlanWrites,
            Deed::Unpacks => Label::PlanUnpacks,
            Deed::Moves => Label::PlanMoves,
        }
    }

    fn fact(self) -> Label {
        match self {
            Deed::Start => Label::FactStartFile,
            Deed::System => Label::FactSystemFile,
            Deed::Replaces => Label::FactReplaces,
            Deed::Deletes => Label::FactDeletes,
            Deed::Removes => Label::FactDeletesFolder,
            Deed::Installs => Label::FactInstalls,
            Deed::Writes => Label::FactWrites,
            Deed::Unpacks => Label::FactUnpacks,
            Deed::Moves => Label::FactMoves,
        }
    }

    fn tone(self) -> Tone {
        if matches!(self, Deed::Start | Deed::System) { Tone::Warn } else { Tone::Plain }
    }
}

/// A change to `path`, and where a moved file goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Change<'a> {
    pub deed: Deed,
    pub path: &'a str,
    to: Option<&'a str>,
}

/// The start-up and system files `plan` changes.
pub fn guarded(plan: &Plan) -> impl Iterator<Item = Change<'_>> {
    plan.guarded().into_iter().map(|path| {
        let deed = if place::is_start_file(path) { Deed::Start } else { Deed::System };
        Change { deed, path, to: None }
    })
}

/// What `effect` changes; a file among `there` is replaced.
fn changed<'a>(effect: Effect<'a>, there: &[String]) -> Change<'a> {
    let (deed, path, to) = match effect {
        Effect::Covers(path) if there.iter().any(|own| paths::is_same(own, path)) => (Deed::Replaces, path, None),
        Effect::Covers(path) => (Deed::Writes, path, None),
        Effect::Fills(path) => (Deed::Unpacks, path, None),
        Effect::Deletes(path) => (Deed::Deletes, path, None),
        Effect::Removes(path) => (Deed::Removes, path, None),
        Effect::Moves { from, to } => (Deed::Moves, from, Some(to)),
    };
    Change { deed, path, to }
}

/// Everything `offered` changes, in the order of `DEEDS`.
pub fn changes(offered: &Offered) -> Vec<Change<'_>> {
    let Some(plan) = offered.plan() else { return Vec::new() };
    let packages = plan.steps.iter().filter_map(|step| match step {
        Step::Install { package } => Some(Change { deed: Deed::Installs, path: name(package), to: None }),
        _ => None,
    });
    let mut all: Vec<Change> = guarded(plan)
        .chain(plan.effects().into_iter().map(|effect| changed(effect, &offered.there)))
        .chain(packages)
        .collect();
    all.sort_by_key(|change| change.deed);
    all
}

/// A line per kind among `changes`, naming what fits.
pub fn lines(changes: &[Change<'_>]) -> Vec<Line> {
    let is_warned = |path: &str| {
        let mut warned = changes.iter().filter(|change| change.deed.tone() == Tone::Warn);
        warned.any(|change| paths::is_same(change.path, path))
    };
    let line = |deed: Deed| {
        // A file named by a warning is not named twice.
        let own = changes.iter().filter(|change| change.deed == deed);
        let named: Vec<&str> = own
            .filter(|change| deed.tone() == Tone::Warn || !is_warned(change.path))
            .map(|change| if deed == Deed::Unpacks { change.path } else { name(change.path) })
            .collect();
        (!named.is_empty())
            .then(|| Line::alone(screens::naming(deed.line(), &named, named.len(), language::locale()), deed.tone()))
    };
    DEEDS.into_iter().filter_map(line).collect()
}

/// A fact per change, its kind named once.
pub fn facts(changes: &[Change<'_>]) -> Vec<Pair> {
    let value = |change: &Change| match change.to {
        Some(to) => language::fill(Label::JobVersionChange, &[change.path, to]),
        None => change.path.to_string(),
    };
    let each = |deed: Deed| listed(deed.fact(), changes.iter().filter(move |change| change.deed == deed).map(value));
    DEEDS.into_iter().flat_map(each).collect()
}

/// `values` under one label, which the first shows.
pub fn listed(label: Label, values: impl IntoIterator<Item = String>) -> Vec<Pair> {
    let first = |at: usize, value| if at == 0 { fact(label, value) } else { Pair::new(String::new(), value) };
    values.into_iter().enumerate().map(|(at, value)| first(at, value)).collect()
}
