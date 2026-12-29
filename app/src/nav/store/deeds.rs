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
    let mut all = guarded(offered, plan);
    let guarded_count = all.len();
    all.extend(unplaced(offered));
    for file in &offered.by_hand {
        let path = file.path.as_str();
        if !all[..guarded_count].iter().any(|change| paths::is_same(change.path, path))
            && let Some(change) = taken(offered, plan, path)
        {
            all.push(change);
        }
    }
    all
}

fn has(among: &[String], path: &str) -> bool {
    among.iter().any(|own| paths::is_same(own, path))
}

/// What `effect` changes where the card has no file.
#[optimize(size)]
fn changed<'a>(effect: Effect<'a>, offered: &Offered) -> Option<Change<'a>> {
    let (deed, path, to) = match effect {
        // `gone` and `replaced` tell the rest.
        Effect::Deletes(_) | Effect::Removes(_) => return None,
        Effect::Covers(path) | Effect::Fills(path) if has(&offered.replaced, path) => return None,
        Effect::Covers(path) => (Deed::Writes, path, None),
        Effect::Fills(path) => (Deed::Unpacks, path, None),
        Effect::Moves { from, to } => (Deed::Moves, from, Some(to)),
    };
    Some(Change { deed, path, to })
}

/// Everything `offered` changes, in the order of `DEEDS`.
#[optimize(size)]
pub fn changes(offered: &Offered) -> Vec<Change<'_>> {
    let Some(plan) = offered.plan() else { return Vec::new() };
    let mut all = guarded(offered, plan);
    let guarded_count = all.len();
    all.extend(unplaced(offered));
    let is_told = |deed: Deed, path: &str, warned: &[Change<'_>]| {
        matches!(deed, Deed::Deletes | Deed::Removes)
            && warned.iter().any(|own| own.deed <= Deed::RemovesSystem && paths::is_same(own.path, path))
    };
    for gone in &offered.gone {
        let deed = gone.deed();
        if !is_told(deed, &gone.path, &all[..guarded_count]) {
            all.push(Change { deed, path: &gone.path, to: None });
        }
    }
    for path in &offered.replaced {
        let deed = if has(&offered.lost, path) { Deed::Loses } else { Deed::Replaces };
        if !is_told(deed, path, &all[..guarded_count]) {
            all.push(Change { deed, path, to: None });
        }
    }
    for effect in plan.effects() {
        if let Some(change) = changed(effect, offered)
            && !is_told(change.deed, change.path, &all[..guarded_count])
        {
            all.push(change);
        }
    }
    for step in &plan.steps {
        if let Step::Install { package } = step {
            all.push(Change { deed: Deed::Installs, path: name(package), to: None });
        }
    }
    all.sort_by_key(|change| change.deed);
    all
}

/// Everything the `chosen` scripts change, each change once.
#[optimize(size)]
pub fn all_changes<'a>(chosen: &[&'a Offered]) -> Vec<Change<'a>> {
    let mut all: Vec<Change> = Vec::new();
    for offered in chosen {
        for change in changes(offered) {
            if !all.contains(&change) {
                all.push(change);
            }
        }
    }
    all.sort_by_key(|change| change.deed);
    all
}

/// What becomes of files that no store placed.
fn fate(deed: Deed) -> Option<Line> {
    // More than one file: the archive alone can count them.
    let many = |label, tone| Some(Line::bound(language::counted(label, 2), tone));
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
    let mut out = Vec::new();
    for deed in DEEDS {
        if let Some(shown) = line(deed) {
            out.push(shown);
            if let Some(after) = fate(deed) {
                out.push(after);
            }
        }
    }
    out
}

/// A toned fact per change, its kind named once.
#[optimize(size)]
pub fn facts(changes: &[Change<'_>]) -> Vec<(Pair, Tone)> {
    let mut out = Vec::new();
    for deed in DEEDS {
        let mut own = Vec::new();
        for change in changes {
            if change.deed == deed {
                let text = match change.to {
                    Some(to) => language::fill(Label::JobVersionChange, &[change.path, to]),
                    None => change.path.to_string(),
                };
                own.push(text);
            }
        }
        let tone = deed.tone();
        for pair in listed(deed.fact(), own) {
            out.push((pair, tone));
        }
    }
    out
}

/// `values` under one label, which the first shows.
#[inline(never)]
#[optimize(size)]
pub fn listed(label: Label, values: Vec<String>) -> Vec<Pair> {
    let mut out = Vec::with_capacity(values.len());
    for (at, value) in values.into_iter().enumerate() {
        out.push(if at == 0 { fact(label, value) } else { Pair::new(String::new(), value) });
    }
    out
}
