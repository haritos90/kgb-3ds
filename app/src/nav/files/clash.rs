//! A paste meeting names its folder holds already.

use server::files::{self as jobs, BESIDE_FROM};
use server::lock::LockExt;
use server::paths;
use server::platform::Entry;
use server::storage::{Change, OnClash, holds_kept, is_on_nand, places_kept};
use server::toast::Toast;
use server::undo::{self, Item};
use ui::Label;
use ui::model::{Command, Key, Line, Prompt, Tone};
use ui::screens::{self, NameRoom};

use super::manager::Clipboard;
use super::prompts::{base, tick};
use super::weighing::Weighing;
use super::{Ask, State};
use crate::app::App;
use crate::language;
use crate::remote::Source;

/// A paste waiting for what its taken names get.
pub struct Clash {
    sources: Vec<String>,
    target: String,
    is_moving: bool,
    /// The taken names, as the sources call them.
    names: Vec<String>,
    /// The tick: taken names land numbered beside.
    pub keeps_both: bool,
    /// The numbered name a lone taken item gets.
    beside: Option<String>,
    /// Replaced items go forever, not to the undo space.
    pub is_lost: bool,
    /// Folders to replace, called lost until they are weighed.
    unweighed: Option<Weighing>,
    /// Bytes the undo space has left for them.
    room: u64,
}

/// The copy or move of `sources` into `target`.
pub(super) fn pasting(sources: Vec<String>, target: String, is_moving: bool, on_clash: OnClash) -> Change {
    if is_moving { Change::Move { sources, target, on_clash } } else { Change::Copy { sources, target, on_clash } }
}

/// Whether `sources` come from `target` itself.
fn is_home(sources: &[String], target: &str) -> bool {
    sources.first().is_some_and(|source| paths::is_same(paths::parent(source), target))
}

/// Whether one of `sources` lies in NAND.
fn are_from_nand(sources: &[String]) -> bool {
    sources.iter().any(|source| is_on_nand(source))
}

/// Undo space left beside the files of `olds`; none: lost.
fn undo_room(app: &App, target: &str, olds: &[Entry]) -> Option<u64> {
    let item = |old: &Entry| {
        let bytes = if old.is_folder { 0 } else { old.size };
        Item::stored(undo::Kind::Replaced, &paths::join(target, &old.name), old.is_folder, bytes)
    };
    let (limit, items) = (undo::limit_now(&app.state), olds.iter().map(item).collect::<Vec<_>>());
    // Each old item takes an entry of its own.
    let keeps = items.len() <= undo::ENTRIES_MAX && undo::would_keep(limit, &items);
    keeps.then(|| limit - items.iter().map(|item| item.bytes).sum::<u64>())
}

/// Names of `sources` that `listed` holds already.
fn taken(listed: &[Entry], sources: &[String], target: &str, is_moving: bool) -> Vec<String> {
    // A move onto itself keeps its refusal.
    if is_moving && is_home(sources, target) {
        return Vec::new();
    }
    let is_listed = |name: &&str| listed.iter().any(|entry| paths::is_same(&entry.name, name));
    sources.iter().map(|source| paths::name(source)).filter(is_listed).map(str::to_string).collect()
}

impl Clash {
    #[cfg(test)]
    pub(in crate::nav) fn for_test(name: &str) -> Clash {
        let old = paths::join("/to", name);
        Clash { is_lost: false, names: vec![name.into()], ..Clash::ending(paths::join("/from", name), &old) }
    }

    /// A copy of `source` over `old`, which undo cannot keep.
    pub(super) fn ending(source: String, old: &str) -> Clash {
        Clash {
            sources: vec![source],
            target: paths::parent(old).to_string(),
            is_moving: false,
            names: vec![old.to_string()],
            keeps_both: false,
            beside: None,
            is_lost: true,
            unweighed: None,
            room: 0,
        }
    }

    /// A copy into the folder it comes from.
    fn is_home(&self) -> bool {
        !self.is_moving && is_home(&self.sources, &self.target)
    }

    /// Whether an item lands as one of the app's files.
    pub fn places_kept(&self) -> bool {
        places_kept(&self.sources, &self.target)
    }

    /// Whether an item comes out of NAND.
    pub fn takes_from_nand(&self) -> bool {
        are_from_nand(&self.sources)
    }

    /// A move between storages keeps refusing to replace.
    fn can_replace(&self) -> bool {
        let crosses = self.is_moving && self.sources.first().is_some_and(|source| jobs::crosses(source, &self.target));
        !self.is_home() && !crosses
    }

    /// Whether Y keeps both, numbering the new ones.
    fn renames(&self) -> bool {
        self.keeps_both || self.is_home()
    }

    /// Whether Y ends an old item for good.
    pub fn loses_old(&self) -> bool {
        self.is_lost && !self.renames()
    }

    /// Takes the folders' weight once known; true when they fit.
    pub fn weigh(&mut self) -> bool {
        let Some(weight) = self.unweighed.as_ref().and_then(Weighing::weight) else { return false };
        self.unweighed = None;
        self.is_lost = weight.bytes > self.room;
        !self.is_lost
    }

    /// The paste as Y answers it.
    pub fn confirmed(self) -> Change {
        let on_clash = if self.renames() { OnClash::Rename } else { OnClash::Replace };
        pasting(self.sources, self.target, self.is_moving, on_clash)
    }

    /// The paste as X answers it: what is there stays.
    pub fn skipped(self) -> Change {
        pasting(self.sources, self.target, self.is_moving, OnClash::Skip)
    }

    /// B cancels, X skips, Y replaces or keeps both.
    pub fn prompt(&self) -> Prompt {
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        if self.is_home() {
            return self.copy_here(&names);
        }
        let both = language::text(Label::PromptKeepBoth);
        let [name, beside] = match (names.as_slice(), &self.beside) {
            ([name], Some(beside)) => screens::told_apart([name, beside], [NameRoom::Heading, NameRoom::Tick(both)]),
            _ => [screens::listed_files(&names, language::locale()), String::new()],
        };
        let title = match names.len() {
            1 => language::string(Label::PromptNameTaken),
            many => language::counted(Label::PromptNamesTaken, many),
        };
        let line = match () {
            () if !self.can_replace() => Some(Line::new(language::string(Label::PromptReplaceAcross), Tone::Muted)),
            () if self.loses_old() => {
                Some(Line::new(language::counted(Label::PromptReplaceLost, names.len()), Tone::Warn))
            }
            () => None,
        };
        let confirm = match () {
            () if self.keeps_both => Some(Label::ButtonPaste),
            () if self.can_replace() => Some(Label::ButtonReplace),
            () => None,
        };
        Prompt {
            choices: vec![tick(Label::PromptKeepBoth, beside, self.keeps_both)],
            alternative: Some(Command::new(Key::X, language::string(Label::ButtonSkipExisting))),
            confirm: confirm.map(|label| Command::new(Key::Y, language::string(label))),
            is_dangerous: confirm == Some(Label::ButtonReplace) && self.is_lost,
            ..base(&title, &name, line.into_iter().collect())
        }
    }

    /// A copy into its own folder can only keep both.
    fn copy_here(&self, names: &[&str]) -> Prompt {
        let [name, line] = match (names, &self.beside) {
            ([name], Some(beside)) => screens::renaming([name, beside], NameRoom::Heading, |name| {
                language::fill(Label::PromptCopyNamed, &[name])
            }),
            _ => [screens::listed_files(names, language::locale()), language::string(Label::PromptCopiesNumbered)],
        };
        Prompt {
            confirm: Some(Command::new(Key::Y, language::string(Label::ButtonPaste))),
            ..base(language::text(Label::PromptCopyHere), &name, vec![Line::new(line, Tone::Muted)])
        }
    }
}

impl State {
    /// Pastes the clipboard here; taken names ask first.
    pub(super) fn paste_here(&mut self, app: &App) -> Option<Ask> {
        let clip = self.manager.clipboard.as_ref()?;
        // On the card, a page could download it.
        if self.source == Source::Page && are_from_nand(&clip.paths) {
            app.refusals.toast(Toast::ConsoleOnly, &[]);
            return None;
        }
        let (sources, target, moving) = (clip.paths.clone(), self.dir.clone(), clip.is_moving);
        let mut names = taken(self.listed(), &sources, &target, moving);
        if names.is_empty() {
            return self.start(app, pasting(sources, target, moving, OnClash::Fail));
        }
        let into = |name: &String| paths::join(&target, name);
        // The prompt names the first; the rest may be counted.
        names.sort_by_key(|name| !holds_kept(&into(name)));
        let beside = match names.as_slice() {
            [name] => self.beside(clip, &into(name)),
            _ => None,
        };
        let mut clash = Clash {
            sources,
            target,
            is_moving: moving,
            names,
            keeps_both: false,
            beside,
            is_lost: false,
            unweighed: None,
            room: 0,
        };
        if clash.can_replace() {
            self.weigh_olds(app, &mut clash);
        }
        Some(Ask::Clash(clash))
    }

    /// Whether Replace loses the old; folders start being weighed.
    fn weigh_olds(&mut self, app: &App, clash: &mut Clash) {
        let is_old = |entry: &&Entry| clash.names.iter().any(|name| paths::is_same(&entry.name, name));
        let olds: Vec<Entry> = self.listed().iter().filter(is_old).cloned().collect();
        let Some(room) = undo_room(app, &clash.target, &olds) else {
            clash.is_lost = true;
            return;
        };
        let folders: Vec<Entry> = olds.into_iter().filter(|old| old.is_folder).collect();
        if folders.is_empty() {
            return;
        }
        let into = |folder: &Entry| paths::join(&clash.target, &folder.name);
        let unweighed = folders.iter().map(into).collect();
        // A folder measured before may have grown.
        *self.manager.measured.locked() = None;
        (clash.is_lost, clash.unweighed, clash.room) = (true, Some(self.weigh(app, &folders, unweighed)), room);
    }

    /// The name Keep both gives `path`, as listed here.
    fn beside(&self, clip: &Clipboard, path: &str) -> Option<String> {
        let dir = clip
            .paths
            .iter()
            .zip(&clip.is_folder)
            .find(|(source, _)| paths::is_same(paths::name(source), paths::name(path)))
            .map_or_else(
                || self.listed().iter().any(|entry| paths::is_same(&entry.name, paths::name(path)) && entry.is_folder),
                |(_, &is_folder)| is_folder,
            );
        let is_free =
            |beside: &str| !self.listed().iter().any(|entry| paths::is_same(&entry.name, paths::name(beside)));
        let beside = paths::free_numbered(path, dir, BESIDE_FROM, is_free)?;
        Some(paths::name(&beside).to_string())
    }
}

#[cfg(test)]
mod tests;
