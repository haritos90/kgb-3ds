//! The screenshot folder, chosen in the Files folder chooser.

use std::time::Instant;

use server::config::Folder;
use server::config::registry::Value;
use ui::model::{Bottom, Top};

use super::State;
use super::settings::{row_at, saved};
use crate::app::App;
use crate::nav::files::chooser::Chose;
use crate::nav::files::{self, prompts::Blocked};
use crate::nav::{Ask, Control, Effect, Frame, Keys};

/// The chooser while open, and whether its keyboard is.
pub(super) struct Chooser {
    files: Box<files::State>,
    is_typing: bool,
}

impl State {
    /// Opens the chooser at `folder`, listed as Files lists.
    pub(super) fn choose_folder(&mut self, frame: &Frame, folder: &Folder) {
        let files = files::State::chooser(frame.app, frame.settings.files, folder.as_str());
        self.chooser = Some(Chooser { files, is_typing: false });
    }

    /// The chooser's own list of files, while open.
    pub fn chooser_files(&mut self) -> Option<&mut files::State> {
        self.chooser.as_mut().map(|chooser| &mut *chooser.files)
    }

    /// Its input while open; a choice goes to the draft.
    pub(super) fn chooser_input(&mut self, frame: &Frame, keys: &Keys) -> Option<Effect> {
        let chooser = self.chooser.as_mut()?;
        Some(match chooser.files.choose_input(frame, keys) {
            Chose::Stay => Effect::None,
            Chose::Type(input) => {
                chooser.is_typing = true;
                Effect::Type(input)
            }
            Chose::Closed => {
                self.chooser = None;
                Effect::None
            }
            Chose::Chosen(path) => self.set_folder(frame, path),
        })
    }

    /// Takes `path` as the folder; a refused one says why.
    fn set_folder(&mut self, frame: &Frame, path: String) -> Effect {
        match Folder::parse(&path) {
            Ok(folder) => {
                row_at(self.setting.cursor()).entry.set(self.edited.edit(saved(frame)), Value::Folder(folder));
                self.chooser = None;
                Effect::None
            }
            Err(failure) => Effect::Ask(Ask::Blocked { name: path, why: Blocked::Folder(failure) }),
        }
    }

    /// Whether the chooser opened the keyboard.
    pub fn take_typing(&mut self) -> bool {
        self.chooser.as_mut().is_some_and(|chooser| std::mem::take(&mut chooser.is_typing))
    }

    /// Makes the folder typed in the chooser.
    pub fn typed(&mut self, app: &App, text: Option<String>) -> Option<Ask> {
        self.chooser.as_mut()?.files.typed(app, text)
    }

    pub(super) fn chooser_prepare(&mut self, frame: &Frame) -> Option<Ask> {
        self.chooser.as_mut()?.files.prepare(frame)
    }

    pub(super) fn chooser_controls(&self) -> Option<Vec<Control>> {
        Some(self.chooser.as_ref()?.files.choose_controls())
    }

    pub(super) fn chooser_top(&self, frame: &Frame) -> Option<Top> {
        Some(self.chooser.as_ref()?.files.top(frame))
    }

    pub(super) fn chooser_bottom(&self, frame: &Frame) -> Option<Bottom> {
        Some(self.chooser.as_ref()?.files.choose_bottom(frame))
    }

    /// Whether the chooser reads a folder; its progress moves.
    pub(super) fn is_choosing_moving(&self) -> bool {
        self.chooser.as_ref().is_some_and(|chooser| chooser.files.is_moving())
    }

    /// When the chooser's resting row is read.
    pub fn until(&self) -> Option<Instant> {
        self.chooser.as_ref()?.files.until()
    }
}
