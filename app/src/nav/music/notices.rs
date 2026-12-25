//! Music tab notices and folder chooser handling.

use server::config::Folder;
use ui::Label;
use ui::model::{Bottom, Command, Key, Line, List, Menu, Notice, Tone, Top};

use super::options::{ListPage, folder_label};
use super::{State, Typing};
use crate::language;
use crate::nav::files::chooser::Chose;
use crate::nav::files::{self, prompts::Blocked};
use crate::nav::{Ask, Effect, Frame, Keys};

impl State {
    /// Opens the folder chooser at the music folder.
    pub(super) fn choose_folder(&mut self, frame: &Frame) {
        self.list_page = ListPage::Browse;
        let chooser = files::State::chooser(frame.app, frame.settings.files, &self.root);
        self.chooser = Some(chooser);
    }

    /// The chooser's own list of files, while open.
    pub fn chooser_files(&mut self) -> Option<&mut files::State> {
        self.chooser.as_deref_mut()
    }

    pub(super) fn chooser_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let Some(chooser) = self.chooser.as_mut() else { return Effect::None };
        match chooser.choose_input(frame, keys) {
            Chose::Stay => Effect::None,
            Chose::Type(input) => {
                self.typing = Some(Typing::Chooser);
                Effect::Type(input)
            }
            Chose::Closed => {
                self.chooser = None;
                Effect::None
            }
            Chose::Chosen(path) => match Folder::parse(&path) {
                Ok(folder) => {
                    frame.app.update_settings(|settings| settings.music_folder = folder);
                    self.chooser = None;
                    Effect::None
                }
                Err(failure) => Effect::Ask(Ask::Blocked { name: path, why: Blocked::Folder(failure) }),
            },
        }
    }
}

pub(super) fn cancel() -> Vec<Command> {
    vec![Command::new(Key::B, language::string(Label::ControlCancel))]
}

pub(super) fn work_notice(folder: &str, label: Label, actions: Vec<Command>) -> Notice {
    let lines = vec![Line::new(language::string(label), Tone::Muted)];
    Notice { title: folder_label(folder), lines, progress: None, actions, pressed: None }
}

/// A notice on top: what is wrong and what helps.
pub(super) fn notice(title: Label, lines: Vec<Line>, action: Label) -> Top {
    let actions = vec![Command::new(Key::A, language::string(action))];
    Top::Notice(Notice { title: language::string(title), lines, progress: None, actions, pressed: None })
}

/// The touch screen under a notice: its buttons, if any.
pub(super) fn actions(labels: &[Label]) -> Bottom {
    Bottom::Menu(Menu {
        title: language::string(Label::TabMusic),
        note: String::new(),
        has_back: false,
        rows: List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
        shift: 0,
        actions: labels.iter().map(|label| Command::new(Key::A, language::string(*label))).collect(),
        header: None,
        picker: None,
    })
}
