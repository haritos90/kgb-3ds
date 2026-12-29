//! Mods folders of games installed nowhere, removed as a job.

use std::io;
use std::sync::Arc;

use server::failure::Failure;
use server::platform::Fs;
use server::state::Note;
use server::titles::mods::{self, Mods as Folder};
use server::toast::Toast;
use ui::Label;
use ui::model::{Bottom, Key, Line, MenuRow, Prompt, Tone};

use super::{Sweep, controls, item, page, question, quiet, refusal, scrolled};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::nav::{Ask, Control, Effect, Frame, Keys};

#[derive(Default)]
pub struct Mods {
    /// The last reading; none until one ends.
    unused: Option<Vec<Folder>>,
    /// Why the last reading failed.
    failed: Option<String>,
    reading: Lane<io::Result<Vec<Folder>>>,
    /// Counts the folders kept, their games in use by now.
    removal: Lane<usize>,
    /// Read again once the lanes are free.
    is_stale: bool,
    /// A title was installing or uninstalling at the last look.
    was_changing: bool,
    /// Pixels the list is scrolled.
    offset: i32,
}

/// Such as "3 folders · 245 MB".
fn summary(folders: &[Folder]) -> String {
    let bytes = folders.iter().map(|folder| folder.bytes).sum();
    let count = language::counted(Label::CountFolders, folders.len());
    language::fill(Label::FilesSummary, &[&count, &language::size(bytes)])
}

impl Mods {
    /// How many could go, once read.
    pub fn count(&self) -> Option<usize> {
        self.unused.as_ref().map(Vec::len)
    }

    /// The page opens at its top, read anew.
    pub fn open(&mut self) {
        self.is_stale = true;
        self.offset = 0;
    }

    /// Takes finished work; reads when due.
    pub fn prepare(&mut self, app: &App, is_shown: bool) {
        if let Some(read) = self.reading.take() {
            if let Err(error) = &read {
                app.state.log(Note::mods_listed_failed(error));
            }
            self.failed = read.as_ref().err().map(|error| language::cause(&Failure::of_io(error).into()));
            self.unused = read.ok();
        }
        if let Some(kept) = self.removal.take() {
            if kept > 0 {
                app.refusals.toast(Toast::TicketsInUse, &[&language::counted(Label::CountFolders, kept)]);
            }
            // The menu's count is read again too.
            (self.unused, self.is_stale) = (None, true);
        }
        // A list read before a title change ended is old.
        let is_changing = app.state.is_changing_titles();
        self.is_stale |= self.was_changing && !is_changing;
        self.was_changing = is_changing;
        let is_due = self.is_stale || is_shown && self.unused.is_none() && self.failed.is_none();
        if is_due && !is_changing && self.reading.is_free() && self.removal.is_free() {
            let (plat, fs): (_, Arc<dyn Fs>) = (app.plat.clone(), app.storages.clone());
            let read = move || mods::unused(plat.as_ref(), &mods::scan(fs.as_ref())?);
            self.is_stale = !self.reading.start(app, read);
        }
    }

    fn rows(&self) -> Vec<MenuRow> {
        let Some(unused) = &self.unused else {
            return vec![quiet(self.failed.clone().unwrap_or_else(|| language::string(Label::EmptyLoading)))];
        };
        if unused.is_empty() {
            return vec![quiet(language::string(Label::EmptyNoUnusedMods))];
        }
        let row =
            |folder: &Folder| item(server::paths::name(&folder.path).to_string(), language::size(folder.bytes), true);
        unused.iter().map(row).collect()
    }

    /// Only a list newer than any title change is offered.
    fn can_remove(&self) -> bool {
        let is_fresh = self.reading.is_free() && !self.is_stale && !self.was_changing;
        is_fresh && self.unused.as_ref().is_some_and(|unused| !unused.is_empty())
    }

    /// Scrolls; A asks before removing them all, unless refused.
    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let app = frame.app;
        self.offset = scrolled(self.offset, keys, self.rows().len());
        let Some(unused) = self.unused.as_ref().filter(|_| keys.is_pressed(Key::A) && self.can_remove()) else {
            return Effect::None;
        };
        if let Some(failure) = refusal(app, !self.removal.is_free(), false) {
            app.refusals.because(Toast::NotStarted, failure);
            return Effect::None;
        }
        let keeps = mods::undo_keeps(&app.state, unused) && !frame.undo_room().is_full;
        Effect::Ask(Ask::Sweep(Sweep::Mods {
            folders: unused.iter().map(|folder| folder.path.clone()).collect(),
            summary: summary(unused),
            keeps,
        }))
    }

    pub fn controls(&self) -> Vec<Control> {
        controls(self.can_remove())
    }

    #[inline(never)]
    pub fn bottom(&self) -> Bottom {
        page(Label::HeadUnusedMods, self.unused.as_deref().map_or_default(summary), self.rows(), self.offset)
    }

    /// Removes `folders` as a job; `keeps` as promised.
    pub fn remove(&mut self, app: &App, folders: Vec<String>, keeps: bool) {
        if let Some(failure) = refusal(app, !self.removal.is_free(), false) {
            app.refusals.because(Toast::NotStarted, failure);
            return;
        }
        let (plat, fs, state): (_, Arc<dyn Fs>, _) = (app.plat.clone(), app.storages.clone(), app.state.clone());
        if !self.removal.start(app, move || mods::remove(plat.as_ref(), fs.as_ref(), &state, &folders, keeps)) {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }
}

/// The question on `count` folders; says whether Undo helps.
pub fn prompt(count: usize, summary: &str, keeps: bool) -> Prompt {
    let cards = Line::new(language::string(Label::PromptModsCardOut), Tone::Warn);
    let undo = if keeps {
        Line::new(language::counted(Label::PromptModsUndo, count), Tone::Muted)
    } else {
        Line::new(language::counted(Label::PromptModsForever, count), Tone::Bad)
    };
    question(Label::PromptUnusedMods, summary.to_string(), vec![cards, undo], None)
}
