//! The texts typed in Files: names and folders.

use std::io;

use server::failure::{Failure, Fault};
use server::paths::{self, NameFault};
use server::platform::Fs;
use server::state::Note;
use server::storage::joined::Storages;
use server::storage::{Change, Storage};
use server::toast::Toast;
use ui::Label;
use ui::model::LineField;

use super::change::Made;
use super::looks::Item;
use super::manager::Typing;
use super::{Ask, Effect, State};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;

/// Room to type a folder's path.
const PATH_CHARS: usize = 1024;

/// What a background folder check resolves to.
pub(super) enum FolderDone {
    GoTo { turn: u32, typed: String, path: Option<String> },
    ConvertFolder { turn: u32, image: Item, typed: String, path: Option<String> },
    Nearest { turn: u32, path: String },
}

/// Cleaned folder path, with the raw typed path for logs.
struct TypedPath {
    path: Option<String>,
    typed: String,
}

/// Cleans a typed folder path; blank segments leave `path` empty.
fn parse_typed(text: &str) -> TypedPath {
    let parts: Vec<&str> = text.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    let typed = format!("/{}", parts.join("/"));
    // The card drops a name's trailing dots and spaces.
    let names: Vec<&str> = parts.iter().map(|part| part.trim_end_matches(['.', ' '])).collect();
    let path = (!names.contains(&"")).then(|| format!("/{}", names.join("/")));
    TypedPath { path, typed }
}

/// Returns `path` when it names an existing folder.
fn stat_folder(storages: &Storages, path: String) -> Option<String> {
    storages.stat(&path).is_ok_and(|entry| entry.is_folder).then_some(path)
}

/// Logs and toasts a missing typed folder.
fn folder_missing(app: &App, typed: &str) {
    app.state.log(Note::folder_missing(typed));
    app.refusals.toast(Toast::FolderMissing, &[typed]);
}

/// Whether the card refuses `name`; logs it and says why.
pub(super) fn refuses(app: &App, name: &str, failed: fn(&str, Fault) -> Note) -> bool {
    let Some(fault) = paths::name_fault(name) else { return false };
    match fault {
        NameFault::Reserved(character) => app.refusals.toast(Toast::NameCharacter, &[&character.to_string()]),
        NameFault::BadEnd => app.refusals.toast(Toast::NameDot, &[]),
        NameFault::TooLong => app.refusals.toast(Toast::NameTooLong, &[]),
    }
    app.state.log(failed(name, Fault::of_io(&Failure::InvalidPath.io(io::ErrorKind::InvalidInput))));
    true
}

impl State {
    /// Opens the keys on `line` for `typing`.
    pub(super) fn type_for(&mut self, typing: Typing, line: LineField) -> Effect {
        self.manager.typing = Some(typing);
        Effect::Type(line)
    }

    /// Opens the keys on the path of `folder`.
    pub(super) fn type_folder(&mut self, typing: Typing, folder: &str) -> Effect {
        self.type_for(typing, LineField::new(folder, language::text(Label::KeyboardFolderPath), PATH_CHARS))
    }

    /// The line for a new folder's or file's name.
    pub fn name_new(&mut self, is_folder: bool) -> LineField {
        let hint = if is_folder { Label::KeyboardFolderName } else { Label::KeyboardFileName };
        // Kept, should the list leave the folder meanwhile.
        self.manager.typing = Some(Typing::New { folder: self.dir.clone(), is_folder });
        LineField::new("", language::text(hint), paths::MAX_NAME_UNITS)
    }

    /// Starts a folder check lane; returns its new turn.
    pub(super) fn next_folder_lane(&mut self) -> u32 {
        self.folder_turn = self.folder_turn.wrapping_add(1);
        self.folder_lane = Lane::default();
        self.folder_turn
    }

    /// Opens the folder at a typed path, checked off-thread.
    fn go_to(&mut self, app: &App, text: &str) {
        let TypedPath { path, typed } = parse_typed(text);
        let Some(path) = path else {
            folder_missing(app, &typed);
            return;
        };
        let turn = self.next_folder_lane();
        let storages = app.storages.clone();
        let logged = typed.clone();
        let started =
            self.folder_lane.start(app, move || FolderDone::GoTo { turn, typed, path: stat_folder(&storages, path) });
        if !started {
            app.state.log(Note::list_failed(&logged, Failure::NoThread));
            app.refusals.because(Toast::NotOpened, Failure::NoThread);
            return;
        }
        self.poll_pending(app);
    }

    /// Checks a Convert destination folder off the screen thread.
    pub(super) fn start_convert_folder(&mut self, app: &App, image: Item, text: &str) -> Option<Ask> {
        let TypedPath { path, typed } = parse_typed(text);
        let Some(path) = path else {
            folder_missing(app, &typed);
            return None;
        };
        let turn = self.next_folder_lane();
        let storages = app.storages.clone();
        let logged = typed.clone();
        let started = self.folder_lane.start(app, move || FolderDone::ConvertFolder {
            turn,
            image,
            typed,
            path: stat_folder(&storages, path),
        });
        if !started {
            app.state.log(Note::convert_failed(&logged, Failure::NoThread));
            app.refusals.because(Toast::NotOpened, Failure::NoThread);
            return None;
        }
        self.take_folder(app)
    }

    /// Takes a completed folder check if still current.
    pub(super) fn take_folder(&mut self, app: &App) -> Option<Ask> {
        let Some(done) = self.folder_lane.take() else {
            if self.is_choosing
                && !self.is_listed
                && self.opening().is_none()
                && self.next.is_none()
                && self.folder_lane.is_free()
            {
                self.open_folder(Storage::Sd.root().into());
            }
            return None;
        };
        match done {
            FolderDone::GoTo { turn, typed, path } => {
                if turn == self.folder_turn && self.opening().is_none() {
                    match path {
                        Some(path) => self.open_folder(path),
                        None => folder_missing(app, &typed),
                    }
                }
                None
            }
            FolderDone::ConvertFolder { turn, image, typed, path } => {
                if turn != self.folder_turn
                    || self.converting.as_ref().is_none_or(|converting| converting.image != image)
                {
                    return None;
                }
                if let Some(path) = path {
                    self.apply_convert_folder(app, &image, path)
                } else {
                    folder_missing(app, &typed);
                    None
                }
            }
            FolderDone::Nearest { turn, path } => {
                if turn == self.folder_turn && !self.is_listed && self.opening().is_none() {
                    self.open_folder(path);
                }
                None
            }
        }
    }

    /// Takes finished entry and folder jobs, returning any prompt.
    pub(super) fn take_pending(&mut self, app: &App) -> Option<Ask> {
        self.take_entries();
        self.take_folder(app)
    }

    /// Takes finished jobs, queueing any refusal prompt.
    pub(super) fn poll_pending(&mut self, app: &App) {
        if let Some(Ask::Blocked { name, why }) = self.take_pending(app) {
            app.refusals.block(&name, why);
        }
    }

    /// Whether a text for this list is still being typed.
    pub fn is_typing(&self) -> bool {
        self.manager.typing.is_some()
    }

    /// Acts on the typed text; a refused name stays.
    pub fn typed(&mut self, app: &App, text: Option<String>) -> Option<Ask> {
        let typing = self.manager.typing.take()?;
        let name = text.map(|typed| typed.trim().to_string())?;
        let (change, made) = match &typing {
            Typing::GoTo => {
                self.go_to(app, &name);
                return None;
            }
            Typing::ConvertFolder => return self.convert_folder(app, &name),
            Typing::ConvertName => {
                let is_taken = self.convert_name(app, &name);
                self.manager.typing = (!is_taken).then_some(typing);
                return None;
            }
            Typing::New { folder, is_folder: true } => {
                (Change::NewFolder { path: paths::join(folder, &name) }, Made::Folder)
            }
            Typing::New { folder, is_folder: false } => {
                (Change::NewFile { path: paths::join(folder, &name) }, Made::File)
            }
            Typing::Rename(from) => {
                (Change::Rename { to: paths::join(paths::parent(from), &name), from: from.clone() }, Made::Rename)
            }
        };
        if refuses(app, &name, made.failed()) {
            self.manager.typing = Some(typing);
            return None;
        }
        self.start(app, change)
    }
}

#[cfg(test)]
mod tests;
