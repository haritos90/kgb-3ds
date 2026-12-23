//! The sheet before an app the Store placed is removed.

use server::failure::Fault;
use server::paths::name;
use server::store::follow::MOST_LISTED;
use server::store::removal::Leaving;
use server::title_id;
use ui::Label;
use ui::model::{FactGroup, Line, Pair, Prompt, Tone};
use ui::screens;

use super::{Need, Outcome, Reading, asking, confirm, more, of_store, unread};
use crate::language;
use crate::nav::fact_page::{fact, group};
use crate::nav::store::deeds::listed;
use crate::nav::store::orders::{Leaves, Wanted};

pub struct Remove {
    wanted: Wanted,
    leaves: Reading<Leaves>,
}

/// `paths` by name in one line under `label`.
fn named<'a>(label: Label, paths: impl Iterator<Item = &'a str>, tone: Tone) -> Option<Line> {
    let names: Vec<&str> = paths.map(name).collect();
    let line = || screens::naming(label, &names, names.len(), language::locale());
    (!names.is_empty()).then(|| Line::alone(line(), tone))
}

/// The first `MOST_LISTED` of `values`, then how many more.
fn bounded(label: Label, count: usize, values: impl Iterator<Item = String>) -> Vec<Pair> {
    listed(label, values.take(MOST_LISTED).chain(more(count, MOST_LISTED)))
}

impl Leaves {
    /// Whether anything on the card goes.
    fn has_files(&self) -> bool {
        !self.removal.files.is_empty() || !self.removal.folders.is_empty()
    }

    /// Something stays and nothing ends: nothing to confirm.
    fn only_stays(&self) -> bool {
        // Its claim to a file of two apps can end.
        !self.has_files() && self.removal.shared.is_empty() && !self.removal.is_gone()
    }

    #[optimize(size)]
    fn lines(&self) -> Vec<Line> {
        let removal = &self.removal;
        let undo = if self.is_kept { Label::PromptModsUndo } else { Label::PromptModsForever };
        let tone = if self.is_kept { Tone::Muted } else { Tone::Bad };
        let count = removal.files.len();
        let undo = (count > 0).then(|| Line::alone(language::counted(undo, count), tone));
        let nothing = removal.is_gone().then(|| Line::alone(language::text(Label::RemovalNothing), Tone::Muted));
        let goes = if removal.files.is_empty() {
            named(Label::PlanRemoves, removal.folders.iter().map(String::as_str), Tone::Plain)
        } else {
            named(Label::PlanDeletes, removal.files.iter().map(|file| file.path.as_str()), Tone::Plain)
        };
        let left = named(Label::RemovalLeft, removal.left.iter().map(String::as_str), Tone::Warn);
        let changed = named(Label::RemovalChanged, removal.changed.iter().map(String::as_str), Tone::Plain);
        let shared = named(Label::RemovalShared, removal.shared.iter().map(|(_, path)| path.as_str()), Tone::Plain);
        let count = removal.titles.len();
        let title = |count| Line::alone(language::counted_with(Label::RemovalTitles, count, &[]), Tone::Warn);
        let titles = (count > 0).then(|| title(count));
        let moved = named(Label::RemovalMoved, removal.moved.iter().map(|moved| moved.to.as_str()), Tone::Plain);
        let unlisted = (removal.unlisted > 0)
            .then(|| Line::alone(language::counted(Label::RemovalUnlisted, removal.unlisted), Tone::Muted));
        let lines = [nothing, goes, undo, left, titles, changed, shared, moved, unlisted];
        screens::sheet_lines(lines.into_iter().flatten().collect(), language::current())
    }
}

impl Remove {
    pub fn new(wanted: Wanted) -> Remove {
        Remove { wanted, leaves: Reading::Waiting }
    }

    pub(super) fn need(&self) -> Option<Need> {
        matches!(self.leaves, Reading::Waiting).then(|| Need::Leaves(Box::new(self.wanted.clone())))
    }

    pub(super) fn show(&mut self, leaves: Result<Leaves, Fault>) {
        self.leaves = Reading::of(leaves);
    }

    #[optimize(size)]
    pub(super) fn confirmed(&mut self) -> Outcome {
        match &self.leaves {
            Reading::Read(leaves) if leaves.only_stays() => Outcome::Stay,
            Reading::Read(leaves) => Outcome::Remove(Box::new(leaves.clone())),
            _ => {
                self.leaves = Reading::Waiting;
                Outcome::Stay
            }
        }
    }

    #[optimize(size)]
    pub(super) fn prompt(&self) -> Prompt {
        let only_stays = matches!(&self.leaves, Reading::Read(leaves) if leaves.only_stays());
        let no = if only_stays { Label::ButtonBack } else { Label::ButtonKeep };
        let asked = asking(language::text(Label::PromptRemoveApp), &self.wanted.app, no);
        let Reading::Read(leaves) = &self.leaves else { return unread(asked, &self.leaves) };
        let button = if leaves.is_kept { Label::ButtonRemove } else { Label::ButtonDelete };
        let confirm = (!only_stays).then(|| confirm(button));
        Prompt { lines: leaves.lines(), confirm, is_dangerous: true, ..asked }
    }

    #[optimize(size)]
    pub(super) fn groups(&self) -> Vec<FactGroup> {
        let app = of_store(&self.wanted.store, vec![fact(Label::GroupApp, self.wanted.app.as_str())]);
        let Reading::Read(leaves) = &self.leaves else { return vec![app] };
        let removal = &leaves.removal;
        let (over, own): (Vec<&Leaving>, Vec<&Leaving>) = removal.files.iter().partition(|file| file.is_replaced);
        let paths =
            |label, files: Vec<&Leaving>| bounded(label, files.len(), files.into_iter().map(|file| file.path.clone()));
        let folders = bounded(Label::FactEmptyFolder, removal.folders.len(), removal.folders.iter().cloned());
        let goes = [paths(Label::FactDeletes, own), paths(Label::FactDeletesReplacement, over), folders].concat();
        let left = bounded(Label::FactStartFile, removal.left.len(), removal.left.iter().cloned());
        let changed = bounded(Label::FactFile, removal.changed.len(), removal.changed.iter().cloned());
        let shared = removal.shared.iter().map(|(app, path)| format!("{app} · {path}"));
        let shared = bounded(Label::GroupApp, removal.shared.len(), shared);
        let titles = removal.titles.iter().map(|id| title_id::hex(*id).to_string());
        let titles = bounded(Label::FactTitleId, removal.titles.len(), titles);
        let moved =
            removal.moved.iter().map(|moved| language::fill(Label::JobVersionChange, &[&moved.from, &moved.to]));
        let moved = bounded(Label::FactMoved, removal.moved.len(), moved);
        let unlisted = (removal.unlisted > 0)
            .then(|| fact(Label::FactNotNoted, language::counted(Label::CountFiles, removal.unlisted)));
        let stays = [left, titles, changed, shared, moved].concat().into_iter().chain(unlisted).collect();
        vec![app, group(Label::GroupGoes, goes), group(Label::GroupStays, stays)]
    }
}
