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
#[inline(never)]
#[optimize(size)]
fn named(label: Label, paths: &[&str], tone: Tone) -> Option<Line> {
    if paths.is_empty() {
        return None;
    }
    let names: Vec<&str> = paths.iter().map(|path| name(path)).collect();
    Some(Line::alone(screens::naming(label, &names, names.len(), language::locale()), tone))
}

/// The first `MOST_LISTED` of `values`, then how many more.
#[inline(never)]
#[optimize(size)]
fn bounded(label: Label, count: usize, mut values: Vec<String>) -> Vec<Pair> {
    values.truncate(MOST_LISTED);
    if let Some(rest) = more(count, MOST_LISTED) {
        values.push(rest);
    }
    listed(label, values)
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
        let goes_paths: Vec<&str> = if removal.files.is_empty() {
            removal.folders.iter().map(String::as_str).collect()
        } else {
            removal.files.iter().map(|file| file.path.as_str()).collect()
        };
        let goes_label = if removal.files.is_empty() { Label::PlanRemoves } else { Label::PlanDeletes };
        let goes = named(goes_label, &goes_paths, Tone::Plain);
        let left_paths: Vec<&str> = removal.left.iter().map(String::as_str).collect();
        let left = named(Label::RemovalLeft, &left_paths, Tone::Warn);
        let changed_paths: Vec<&str> = removal.changed.iter().map(String::as_str).collect();
        let changed = named(Label::RemovalChanged, &changed_paths, Tone::Plain);
        let shared_paths: Vec<&str> = removal.shared.iter().map(|(_, path)| path.as_str()).collect();
        let shared = named(Label::RemovalShared, &shared_paths, Tone::Plain);
        let count = removal.titles.len();
        let title = |count| Line::alone(language::counted_with(Label::RemovalTitles, count, &[]), Tone::Warn);
        let titles = (count > 0).then(|| title(count));
        let moved_paths: Vec<&str> = removal.moved.iter().map(|moved| moved.to.as_str()).collect();
        let moved = named(Label::RemovalMoved, &moved_paths, Tone::Plain);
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
        let paths = |label, files: Vec<&Leaving>| {
            bounded(label, files.len(), files.into_iter().take(MOST_LISTED).map(|file| file.path.clone()).collect())
        };
        let mut goes = paths(Label::FactDeletes, own);
        goes.extend(paths(Label::FactDeletesReplacement, over));
        goes.extend(bounded(
            Label::FactEmptyFolder,
            removal.folders.len(),
            removal.folders.iter().take(MOST_LISTED).cloned().collect(),
        ));
        let mut stays =
            bounded(Label::FactStartFile, removal.left.len(), removal.left.iter().take(MOST_LISTED).cloned().collect());
        stays.extend(bounded(
            Label::FactTitleId,
            removal.titles.len(),
            removal.titles.iter().take(MOST_LISTED).map(|id| title_id::hex(*id).to_string()).collect(),
        ));
        stays.extend(bounded(
            Label::FactFile,
            removal.changed.len(),
            removal.changed.iter().take(MOST_LISTED).cloned().collect(),
        ));
        stays.extend(bounded(
            Label::GroupApp,
            removal.shared.len(),
            removal.shared.iter().take(MOST_LISTED).map(|(app, path)| format!("{app} · {path}")).collect(),
        ));
        stays.extend(bounded(
            Label::FactMoved,
            removal.moved.len(),
            removal
                .moved
                .iter()
                .take(MOST_LISTED)
                .map(|moved| language::fill(Label::JobVersionChange, &[&moved.from, &moved.to]))
                .collect(),
        ));
        if removal.unlisted > 0 {
            stays.push(fact(Label::FactNotNoted, language::counted(Label::CountFiles, removal.unlisted)));
        }
        vec![app, group(Label::GroupGoes, goes), group(Label::GroupStays, stays)]
    }
}
