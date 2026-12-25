//! What a script does, in lines and in facts.

use server::paths::{self, name};
use server::store::place;
use server::store::script::{Effect, Plan, Step};
use ui::Label;
use ui::model::{FactGroup, Line, Pair, Tone};
use ui::screens;

use super::orders::{Gone, Offered, fills, footprint};
use crate::language;
use crate::nav::fact_page::{fact, toned_group};

/// One kind of change; those that cost most come first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Deed {
    /// Deletes what the console starts from.
    DeletesStart,
    /// Deletes a file of the console's own software.
    DeletesSystem,
    /// Deletes a folder of either.
    RemovesSystem,
    /// Changes what the console starts from.
    Start,
    /// Changes a file of the console's own software.
    System,
    Deletes,
    Removes,
    /// Replaces a file that undo has no room for.
    Loses,
    /// Fills an app folder no store placed, undo being off.
    LosesUnplaced,
    /// The same while undo keeps files.
    Unplaced,
    Replaces,
    Installs,
    Writes,
    Unpacks,
    Moves,
}

const DEEDS: [Deed; 15] = [
    Deed::DeletesStart,
    Deed::DeletesSystem,
    Deed::RemovesSystem,
    Deed::Start,
    Deed::System,
    Deed::Deletes,
    Deed::Removes,
    Deed::Loses,
    Deed::LosesUnplaced,
    Deed::Unplaced,
    Deed::Replaces,
    Deed::Installs,
    Deed::Writes,
    Deed::Unpacks,
    Deed::Moves,
];

impl Deed {
    #[optimize(size)]
    fn line(self) -> Label {
        match self {
            Deed::DeletesStart => Label::PlanDeletesStart,
            Deed::DeletesSystem => Label::PlanDeletesSystem,
            Deed::Start => Label::PlanStartFiles,
            Deed::System => Label::PlanSystemFiles,
            Deed::LosesUnplaced | Deed::Unplaced => Label::PlanUnplaced,
            Deed::Loses => Label::PlanLoses,
            Deed::Replaces => Label::PlanReplaces,
            Deed::Deletes => Label::PlanDeletes,
            Deed::Removes | Deed::RemovesSystem => Label::PlanRemoves,
            Deed::Installs => Label::PlanInstalls,
            Deed::Writes => Label::PlanWrites,
            Deed::Unpacks => Label::PlanUnpacks,
            Deed::Moves => Label::PlanMoves,
        }
    }

    #[optimize(size)]
    fn fact(self) -> Label {
        match self {
            Deed::DeletesStart => Label::FactDeletesStart,
            Deed::DeletesSystem => Label::FactDeletesSystem,
            Deed::Start => Label::FactStartFile,
            Deed::System => Label::FactSystemFile,
            Deed::LosesUnplaced | Deed::Unplaced => Label::FactUnplaced,
            Deed::Loses => Label::FactLoses,
            Deed::Replaces => Label::FactReplaces,
            Deed::Deletes => Label::FactDeletes,
            Deed::Removes | Deed::RemovesSystem => Label::FactDeletesFolder,
            Deed::Installs => Label::FactInstalls,
            Deed::Writes => Label::FactWrites,
            Deed::Unpacks => Label::FactUnpacks,
            Deed::Moves => Label::FactMoves,
        }
    }

    /// Whether its line alone names every path.
    fn is_warning(self) -> bool {
        self <= Deed::System || self.is_unplaced()
    }

    /// Whether a group of its own tells of it.
    pub fn is_unplaced(self) -> bool {
        matches!(self, Deed::LosesUnplaced | Deed::Unplaced)
    }

    /// Red for what goes, a warning for start-up files.
    fn tone(self) -> Tone {
        match self {
            Deed::DeletesStart
            | Deed::DeletesSystem
            | Deed::RemovesSystem
            | Deed::Deletes
            | Deed::Removes
            | Deed::Loses
            | Deed::LosesUnplaced => Tone::Bad,
            Deed::Start | Deed::System | Deed::Unplaced => Tone::Warn,
            Deed::Replaces | Deed::Installs | Deed::Writes | Deed::Unpacks | Deed::Moves => Tone::Plain,
        }
    }
}

impl Gone {
    fn deed(&self) -> Deed {
        if self.is_folder { Deed::Removes } else { Deed::Deletes }
    }
}

/// A change to `path`, and where a moved file goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Change<'a> {
    pub deed: Deed,
    pub path: &'a str,
    to: Option<&'a str>,
}

/// Whether `path` is in the card's root, as `/boot.firm` is.
pub fn is_in_root(path: &str) -> bool {
    paths::parent(path) == "/"
}

/// The start-up and system files `offered` changes, worst first.
#[optimize(size)]
fn guarded<'a>(offered: &'a Offered, plan: &'a Plan) -> Vec<Change<'a>> {
    let effects = plan.effects();
    // Deleted under the name that a move gave it.
    let moved = |path: &str| offered.gone.iter().find(|gone| paths::is_same(&gone.path, path)).map(Gone::deed);
    let deed = |path: &str| {
        let is_start = place::is_start_file(path);
        let is_put = effects.iter().any(|effect| match effect {
            Effect::Covers(own) | Effect::Moves { to: own, .. } => paths::is_same(own, path),
            _ => false,
        });
        let deleted = effects.iter().find_map(|effect| match effect {
            Effect::Deletes(own) if paths::is_same(own, path) => Some(Deed::Deletes),
            Effect::Removes(own) if paths::is_same(own, path) => Some(Deed::Removes),
            _ => None,
        });
        match deleted.or_else(|| moved(path)) {
            Some(Deed::Removes) if !is_put => Deed::RemovesSystem,
            Some(_) if !is_put && is_start => Deed::DeletesStart,
            Some(_) if !is_put => Deed::DeletesSystem,
            _ if is_start => Deed::Start,
            _ => Deed::System,
        }
    };
    let mut all: Vec<Change> =
        plan.guarded().into_iter().map(|path| Change { deed: deed(path), path, to: None }).collect();
    all.sort_by_key(|change| (change.deed, !is_in_root(change.path)));
    all
}

/// What `plan` does to the file `path`, placed by hand.
fn taken<'a>(offered: &'a Offered, plan: &'a Plan, path: &'a str) -> Option<Change<'a>> {
    let change = |deed, to| Some(Change { deed, path, to });
    if footprint(plan, path) {
        return change(Deed::Replaces, None);
    }
    if offered.gone.iter().any(|gone| fills(&gone.path, path)) {
        return change(Deed::Deletes, None);
    }
    plan.effects().into_iter().find_map(|effect| match effect {
        Effect::Moves { from, to } if paths::is_same(from, path) => change(Deed::Moves, Some(to)),
        _ => None,
    })
}

/// The app's folders `offered` fills over files no store placed.
fn unplaced(offered: &Offered) -> impl Iterator<Item = Change<'_>> {
    let deed = if offered.has_undo { Deed::Unplaced } else { Deed::LosesUnplaced };
    offered.agreed.folders.iter().map(move |path| Change { deed, path, to: None })
}

/// What a yes to `offered` among others has to name.
pub fn named(offered: &Offered) -> Vec<Change<'_>> {
    let Some(plan) = offered.plan() else { return Vec::new() };
    let warned = guarded(offered, plan);
    let is_told = |path: &str| warned.iter().any(|change| paths::is_same(change.path, path));
    let by_hand = offered.by_hand.iter().map(|file| file.path.as_str()).filter(|path| !is_told(path));
    let taken: Vec<Change> = by_hand.filter_map(|path| taken(offered, plan, path)).collect();
    warned.into_iter().chain(unplaced(offered)).chain(taken).collect()
}

/// What `effect` changes on the card `offered` was read from.
#[optimize(size)]
fn changed<'a>(effect: Effect<'a>, offered: &Offered) -> Vec<Change<'a>> {
    let has = |among: &[String], path: &str| among.iter().any(|own| paths::is_same(own, path));
    let is_there = |path: &str| has(&offered.there, path);
    let replaces = |path: &str| if has(&offered.lost, path) { Deed::Loses } else { Deed::Replaces };
    let one = |deed, path| vec![Change { deed, path, to: None }];
    match effect {
        // `gone` tells these by the card's names.
        Effect::Deletes(_) | Effect::Removes(_) => Vec::new(),
        Effect::Covers(path) => one(if is_there(path) { replaces(path) } else { Deed::Writes }, path),
        // A folder is never told as there.
        Effect::Fills(path) => one(if is_there(path) { replaces(path) } else { Deed::Unpacks }, path),
        Effect::Moves { from, to } => {
            let moved = Change { deed: Deed::Moves, path: from, to: Some(to) };
            is_there(to).then(|| Change { deed: replaces(to), path: to, to: None }).into_iter().chain([moved]).collect()
        }
    }
}

/// Everything `offered` changes, in the order of `DEEDS`.
#[optimize(size)]
pub fn changes(offered: &Offered) -> Vec<Change<'_>> {
    let Some(plan) = offered.plan() else { return Vec::new() };
    let packages = plan.steps.iter().filter_map(|step| match step {
        Step::Install { package } => Some(Change { deed: Deed::Installs, path: name(package), to: None }),
        _ => None,
    });
    let warned = guarded(offered, plan);
    let is_told = |change: &Change| {
        let is_deletion = matches!(change.deed, Deed::Deletes | Deed::Removes);
        let is_same = |own: &Change| own.deed <= Deed::RemovesSystem && paths::is_same(own.path, change.path);
        is_deletion && warned.iter().any(is_same)
    };
    let effects = plan.effects().into_iter().flat_map(|effect| changed(effect, offered));
    let gone = offered.gone.iter().map(|gone| Change { deed: gone.deed(), path: &gone.path, to: None });
    let plain: Vec<Change> = gone.chain(effects).filter(|change| !is_told(change)).chain(packages).collect();
    let mut all: Vec<Change> = warned.into_iter().chain(unplaced(offered)).chain(plain).collect();
    all.sort_by_key(|change| change.deed);
    all
}

/// Everything the `chosen` scripts change, each change once.
#[optimize(size)]
pub fn all_changes<'a>(chosen: &[&'a Offered]) -> Vec<Change<'a>> {
    let mut all: Vec<Change> = Vec::new();
    for change in chosen.iter().flat_map(|offered| changes(offered)) {
        if !all.contains(&change) {
            all.push(change);
        }
    }
    all.sort_by_key(|change| change.deed);
    all
}

/// What becomes of files that no store placed.
fn fate(deed: Deed) -> Option<Line> {
    // More than one file: the archive alone can count them.
    let many = |label, tone| Some(Line::alone(language::counted(label, 2), tone));
    match deed {
        Deed::Unplaced => many(Label::PromptModsUndo, Tone::Muted),
        Deed::LosesUnplaced => many(Label::PromptModsForever, Tone::Bad),
        _ => None,
    }
}

/// The same in full, for the page about `app`.
#[optimize(size)]
pub fn unplaced_group(chosen: &[&Offered], app: &str) -> Option<FactGroup> {
    let mut own = all_changes(chosen);
    own.retain(|change| change.deed.is_unplaced());
    let fate = fate(own.first()?.deed)?;
    let lines = vec![language::fill(Label::NoteUnplaced, &[app]), fate.text];
    Some(FactGroup { lines, ..toned_group(Label::GroupUnplaced, facts(&own)) })
}

/// A line per kind among `changes`; warnings name every file.
#[optimize(size)]
pub fn lines(changes: &[Change<'_>]) -> Vec<Line> {
    let is_warned = |path: &str| {
        let mut warned = changes.iter().filter(|change| change.deed.is_warning());
        warned.any(|change| paths::is_same(change.path, path))
    };
    let line = |deed: Deed| {
        // A file named by a warning is not named twice.
        let own = changes.iter().filter(|change| change.deed == deed);
        let named: Vec<&str> = own
            .filter(|change| deed.is_warning() || !is_warned(change.path))
            .map(|change| if deed == Deed::Unpacks { change.path } else { name(change.path) })
            .collect();
        if named.is_empty() {
            return None;
        }
        Some(if deed.is_warning() {
            Line::alone(screens::naming_all(deed.line(), &named, language::current()), deed.tone())
        } else {
            Line::alone(screens::naming(deed.line(), &named, named.len(), language::locale()), deed.tone())
        })
    };
    let lines = |deed: Deed| line(deed).into_iter().flat_map(move |line| [line].into_iter().chain(fate(deed)));
    DEEDS.into_iter().flat_map(lines).collect()
}

/// A toned fact per change, its kind named once.
#[optimize(size)]
pub fn facts(changes: &[Change<'_>]) -> Vec<(Pair, Tone)> {
    let value = |change: &Change| match change.to {
        Some(to) => language::fill(Label::JobVersionChange, &[change.path, to]),
        None => change.path.to_string(),
    };
    let each = |deed: Deed| {
        let own = changes.iter().filter(move |change| change.deed == deed).map(value);
        listed(deed.fact(), own).into_iter().map(move |fact| (fact, deed.tone()))
    };
    DEEDS.into_iter().flat_map(each).collect()
}

/// `values` under one label, which the first shows.
pub fn listed(label: Label, values: impl IntoIterator<Item = String>) -> Vec<Pair> {
    let first = |at: usize, value| if at == 0 { fact(label, value) } else { Pair::new(String::new(), value) };
    values.into_iter().enumerate().map(|(at, value)| first(at, value)).collect()
}
