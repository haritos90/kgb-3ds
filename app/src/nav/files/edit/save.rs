//! Saving the text, and the questions about leaving it.

use std::sync::Arc;

use server::failure::Failure;
use server::paths;
use server::platform::Fs;
use server::state::{Note, Reach};
use server::storage::joined::Storages;
use server::storage::{self, Change, Storage};
use server::text::edit::{self, Draft, Over, Saved};
use server::toast::Toast;
use ui::Label;
use ui::model::{Command, Key, Line, Prompt, Tone};
use ui::screens::{self, NameRoom};

use super::Wrote;
use crate::app::App;
use crate::language;
use crate::nav::files::prompts::base;
use crate::nav::files::{Ask, Frame, State};

/// Drops the unsaved text; not a key that edits it.
pub const DISCARD: Key = Key::Start;

/// What follows a save or discard that ends editing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Then {
    /// Back to the folder.
    Close,
    /// Out of the app.
    Exit,
}

/// The file's name in a question.
fn named(path: &str) -> String {
    screens::file_name(paths::name(path), NameRoom::Heading)
}

/// What a question says of the old version.
fn old_version(keeps_old: bool, is_nand: bool, kept: Label) -> Vec<Line> {
    match (keeps_old, is_nand) {
        (true, _) => vec![Line::new(language::string(kept), Tone::Muted)],
        (false, true) => vec![Line::new(language::string(Label::PromptNandNoUndo), Tone::Warn)],
        (false, false) => Vec::new(),
    }
}

/// Unsaved text: save it, drop it, or keep editing.
pub struct Unsaved {
    path: String,
    then: Then,
    /// What the app does by itself once it is answered.
    next: Option<Label>,
    keeps_old: bool,
    is_nand: bool,
}

impl Unsaved {
    pub fn new(app: &App, path: &str, then: Then) -> Unsaved {
        let keeps_old = edit::keeps_old(&app.state, path);
        Unsaved { path: path.to_string(), then, next: None, keeps_old, is_nand: storage::is_on_nand(path) }
    }

    /// Asked because `next` waits for the answer.
    pub fn before(self, next: Label) -> Unsaved {
        Unsaved { next: Some(next), ..self }
    }

    /// Whether it opened by itself, with nobody there perhaps.
    pub fn is_raised(&self) -> bool {
        self.next.is_some()
    }

    pub fn then(&self) -> Then {
        self.then
    }

    pub fn prompt(&self) -> Prompt {
        let next = self.next.iter().map(|next| Line::new(language::string(*next), Tone::Plain));
        let lines = next.chain(old_version(self.keeps_old, self.is_nand, Label::PromptOldInUndo)).collect();
        Prompt {
            alternative: Some(Command::new(DISCARD, language::string(Label::ButtonDiscard))),
            cancel: Command::new(Key::B, language::string(Label::ButtonKeepEditing)),
            confirm: Some(Command::new(Key::Y, language::string(Label::ButtonSave))),
            is_dangerous: self.is_nand,
            ..base(language::text(Label::PromptSaveChanges), &named(&self.path), lines)
        }
    }
}

/// The file changed on the card since it was opened.
pub struct Changed {
    path: String,
    /// When it changed, as the clock reads it.
    since: Option<String>,
    then: Option<Then>,
    keeps_old: bool,
    is_nand: bool,
}

impl Changed {
    #[cfg(test)]
    pub(in crate::nav) fn for_test(path: &str) -> Changed {
        Changed { path: path.into(), since: None, then: None, keeps_old: false, is_nand: false }
    }

    pub fn then(&self) -> Option<Then> {
        self.then
    }

    /// Whether the undo space keeps the version it replaces.
    pub fn keeps_old(&self) -> bool {
        self.keeps_old
    }

    pub fn prompt(&self) -> Prompt {
        let since =
            self.since.iter().map(|time| Line::new(language::fill(Label::PromptChangedSince, &[time]), Tone::Plain));
        let lines = since.chain(old_version(self.keeps_old, self.is_nand, Label::PromptOtherInUndo)).collect();
        Prompt {
            cancel: Command::new(Key::B, language::string(Label::ButtonKeepEditing)),
            confirm: Some(Command::new(Key::Y, language::string(Label::ButtonReplace))),
            is_dangerous: self.is_nand,
            ..base(language::text(Label::PromptReplaceChanged), &named(&self.path), lines)
        }
    }
}

impl State {
    /// Starts saving; in locked NAND it waits for keys.
    pub fn save_text(&mut self, app: &App, then: Option<Then>, is_replacing: bool) -> Option<Ask> {
        let session = self.session.as_mut()?;
        session.then = then;
        let path = session.path.clone();
        self.start(app, Change::SaveEdit { path, is_replacing })
    }

    /// Writes the text over its file, off the screen thread.
    pub(in crate::nav::files) fn run_save(
        &mut self,
        app: &App,
        storages: &Storages,
        path: String,
        over: Over<'static>,
        reach: Reach,
    ) {
        let Some(session) = self.session.as_mut().filter(|session| session.path == path) else { return };
        if !session.saving.is_free() {
            return;
        }
        let (text, has_bom, seen) = (session.document.text().to_string(), session.has_bom, session.seen);
        let fs: Arc<dyn Fs> = Arc::new(storages.toward(Storage::of(&path).unwrap_or(Storage::Sd)));
        let state = app.state.clone();
        let named = path.clone();
        let job = move || {
            let draft = Draft { path: &path, text: &text, has_bom, seen, reach };
            let result = edit::save(fs.as_ref(), &state, &draft, over);
            Wrote { result, text }
        };
        if !session.saving.start(app, job) {
            app.state.log(Note::save_failed(&named, Failure::NoThread));
            app.refusals.because(Toast::NotSaved, Failure::NoThread);
        }
    }

    /// Takes a finished save: says how it went, may leave.
    pub(in crate::nav::files) fn saved(&mut self, frame: &Frame) -> Option<Ask> {
        let session = self.session.as_mut()?;
        let wrote = session.saving.take()?;
        let app = frame.app;
        match wrote.result {
            Ok(Saved::Done { undo, seen }) => {
                session.seen = seen;
                // Typing since the save keeps the file unsaved.
                if session.document.text() == wrote.text {
                    session.document.mark_saved();
                }
                app.refusals.toast(if undo.is_some() { Toast::Saved } else { Toast::SavedUnkept }, &[]);
                self.is_stale = true;
                let then = session.then.take().filter(|_| !session.document.is_unsaved());
                match then {
                    Some(Then::Close) => self.leave_edit(),
                    Some(Then::Exit) => session.is_exit_due = true,
                    None => {}
                }
                None
            }
            Ok(Saved::Changed { mtime }) => {
                let then = session.then.take();
                let path = session.path.clone();
                let since = mtime.map(|mtime| language::clock(mtime, frame.settings.time));
                let (keeps_old, is_nand) = (edit::keeps_old(&app.state, &path), storage::is_on_nand(&path));
                Some(Ask::ReplaceChanged(Changed { path, since, then, keeps_old, is_nand }))
            }
            Err(fault) => {
                session.then = None;
                app.refusals.because(Toast::NotSaved, fault.failure);
                None
            }
        }
    }
}
