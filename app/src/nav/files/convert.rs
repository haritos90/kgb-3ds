//! The Convert page: where an image's CIA goes, and how.

use std::io;

use server::cci::{self, CIA_EXTENSION};
use server::failure::Failure;
use server::file_type::{self, FileType};
use server::install::Identity;
use server::paths;
use server::platform::Package;
use server::state::Note;
use server::storage::{Storage, is_on_nand, is_undo};
use server::toast::Toast;
use ui::Label;
use ui::model::{Bottom, Cell, Grid, Key, LineField};

use super::looks::{Found, Item};
use super::manager::Typing;
use super::prompts::Blocked;
use super::queue::Work;
use super::work::Converted;
use super::{Ask, Effect, Frame, Keys, Page, State, actions, storages};
use crate::app::App;
use crate::language;
use crate::remote::Source;

/// One cell of the Convert page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Folder,
    Name,
    Convert,
    Install,
}

const CHOICES: [Choice; 4] = [Choice::Folder, Choice::Name, Choice::Convert, Choice::Install];

/// The image the page converts, and where its CIA goes.
pub struct Converting {
    pub(super) image: Item,
    folder: String,
    /// The CIA's file name.
    name: String,
    /// The CIA's size.
    bytes: u64,
    /// What the CIA installs.
    package: Identity,
}

impl Converting {
    fn cell(&self, choice: Choice) -> Cell {
        let (label, value) = match choice {
            Choice::Folder => (Label::ConvertFolder, self.folder.clone()),
            Choice::Name => (Label::ConvertName, self.name.clone()),
            Choice::Convert => (Label::ConvertStart, language::size(self.bytes)),
            // Games install to the SD card.
            Choice::Install => (Label::ConvertInstall, storages::name(Storage::Sd).to_string()),
        };
        let opens_more = matches!(choice, Choice::Folder | Choice::Name);
        Cell { label: language::string(label), value, is_enabled: true, is_current: false, opens_more, switch: None }
    }
}

/// `name` ending in `.cia`.
fn with_extension(name: &str) -> String {
    let is_cia = file_type::of(name).and_then(FileType::package) == Some(Package::Cia);
    if is_cia { name.to_string() } else { format!("{name}{CIA_EXTENSION}") }
}

impl State {
    /// Opens the Convert page; waits for an unknown look.
    pub(super) fn convert(&mut self, item: Item) -> Effect {
        if self.looks.get(&item).is_some() {
            return self.convert_open(&item).map_or(Effect::None, Effect::Ask);
        }
        // Looked at once more, though an earlier look failed.
        self.asked = None;
        self.pending = Some(item);
        Effect::None
    }

    /// The page for a convertible image, else the reason.
    pub(super) fn convert_open(&mut self, item: &Item) -> Option<Ask> {
        match &self.looks.get(item)?.found {
            Found::Image(Ok(facts)) => {
                let name = cci::file_name(facts.name.as_deref(), &item.path);
                let folder = paths::parent(&item.path).to_string();
                let (image, bytes, package) = (item.clone(), facts.bytes, facts.package);
                self.converting = Some(Converting { image, folder, name, bytes, package });
                self.folder_turn = self.folder_turn.wrapping_add(1);
                self.page = Page::Convert { cursor: 0 };
                None
            }
            Found::Image(Err(failure)) => {
                Some(Ask::Blocked { name: item.name().to_string(), why: Blocked::Image(*failure) })
            }
            _ => None,
        }
    }

    /// A or a tap chooses a cell; B goes back.
    pub(super) fn convert_input(&mut self, frame: &Frame, keys: &Keys, cursor: usize) -> Effect {
        if keys.is_pressed(Key::B) || self.converting.is_none() {
            self.converting = None;
            self.folder_turn = self.folder_turn.wrapping_add(1);
            self.page = Page::List;
            return Effect::None;
        }
        let cursor = actions::step(cursor, CHOICES.len(), 1, keys.up_down, 0);
        let tapped = keys.row.filter(|i| *i < CHOICES.len());
        let chosen = tapped.or(keys.is_pressed(Key::A).then_some(cursor));
        self.page = Page::Convert { cursor: chosen.unwrap_or(cursor) };
        let Some(converting) = &self.converting else { return Effect::None };
        match chosen.map(|i| CHOICES[i]) {
            Some(Choice::Folder) => {
                let folder = converting.folder.clone();
                self.type_folder(Typing::ConvertFolder, &folder)
            }
            Some(Choice::Name) => {
                let hint = language::text(Label::KeyboardCiaName);
                let line = LineField::file(&converting.name, hint, paths::MAX_NAME_UNITS);
                self.type_for(Typing::ConvertName, line)
            }
            Some(Choice::Convert) => self.start_convert(frame, false),
            Some(Choice::Install) => self.start_convert(frame, true),
            None => Effect::None,
        }
    }

    /// Why the CIA file cannot be written, if so.
    fn file_refused(&self, frame: &Frame, converting: &Converting) -> Option<Failure> {
        let target = paths::join(&converting.folder, &converting.name);
        let free = Storage::of(&target).and_then(|storage| self.room(frame, storage)).map(|space| space.free);
        free.and_then(|free| cci::file_refusal(converting.bytes, free))
    }

    /// Starts the job; a refused file keeps the page open.
    fn start_convert(&mut self, frame: &Frame, is_direct: bool) -> Effect {
        let Some(converting) = &self.converting else { return Effect::None };
        if let Some(failure) = (!is_direct).then(|| self.file_refused(frame, converting)).flatten() {
            return Effect::Ask(Ask::Blocked { name: converting.name.clone(), why: Blocked::Image(failure) });
        }
        let Some(Converting { image, folder, name, package, .. }) = self.converting.take() else {
            return Effect::None;
        };
        self.folder_turn = self.folder_turn.wrapping_add(1);
        self.page = Page::List;
        let chosen = (self.source == Source::Console).then_some(package);
        let to =
            if is_direct { Converted::Install { name, chosen } } else { Converted::File(paths::join(&folder, &name)) };
        self.submit(frame.app, Work::Convert { path: image.path, to });
        Effect::None
    }

    /// Checks a typed SD card folder off the screen thread.
    pub(super) fn convert_folder(&mut self, app: &App, text: &str) -> Option<Ask> {
        let image = self.converting.as_ref()?.image.clone();
        self.start_convert_folder(app, image, text)
    }

    /// Applies a resolved SD card folder; says why not.
    pub(super) fn apply_convert_folder(&mut self, app: &App, image: &Item, path: String) -> Option<Ask> {
        let converting = self.converting.as_mut().filter(|converting| converting.image == *image)?;
        if !is_on_nand(&path) && !is_undo(&path) {
            converting.folder = path;
            return None;
        }
        let refused = if is_undo(&path) { Failure::UndoPrivate } else { Failure::NotOnCard };
        app.state.log(Note::convert_failed(&path, refused.io(io::ErrorKind::PermissionDenied)));
        Some(Ask::Blocked { name: path, why: Blocked::Folder(refused) })
    }

    /// Takes a typed CIA name; `.cia` is added when missing.
    pub(super) fn convert_name(&mut self, app: &App, text: &str) {
        let name = with_extension(text);
        match self.converting.as_mut() {
            Some(converting) if paths::is_valid_name(&name) => converting.name = name,
            _ => {
                let refused = Failure::InvalidPath.io(io::ErrorKind::InvalidInput);
                app.state.log(Note::convert_failed(&name, &refused));
                app.refusals.toast(Toast::NameNotAllowed, &[&name]);
            }
        }
    }

    pub(super) fn convert_bottom(&self, cursor: usize) -> Option<Bottom> {
        let converting = self.converting.as_ref()?;
        Some(Bottom::Grid(Grid {
            title: language::string(Label::HeadConvert),
            note: converting.image.name().to_string(),
            columns: 1,
            cells: CHOICES.iter().map(|choice| converting.cell(*choice)).collect(),
            cursor,
        }))
    }
}

#[cfg(test)]
mod tests;
