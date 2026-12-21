//! Files as a folder chooser: SD card folders alone.

use server::config::Layout;
use server::paths;
use server::platform::Fs;
use server::storage::Storage;
use server::storage::joined::Storages;
use ui::Label;
use ui::model::controls::files;
use ui::model::{Acts, Bottom, FilePanel, Key};
use ui::screens::FILE_LIST_ROWS;

use super::typing::FolderDone;
use super::{Frame, Keys, State, TextInput};
use crate::app::App;
use crate::language;
use crate::nav::control::Control;

/// What a frame's input did to the chooser.
pub enum Chose {
    Stay,
    /// The folder shown, chosen by its path.
    Chosen(String),
    /// Left without a choice.
    Closed,
    /// The keyboard opens for a new folder's name.
    Type(TextInput),
}

/// `path`, else its nearest parent folder on the SD card.
fn nearest(storages: &Storages, path: &str) -> String {
    let mut at = path.to_string();
    while at != Storage::Sd.root() {
        let is_folder = Storage::of(&at) == Some(Storage::Sd) && storages.stat(&at).is_ok_and(|entry| entry.is_folder);
        if is_folder {
            return at;
        }
        at = paths::parent(&at).to_string();
    }
    at
}

impl State {
    /// Opens at `path`, else its nearest folder, listed as `layout`.
    pub fn chooser(app: &App, layout: Layout, path: &str) -> Box<State> {
        let mut chooser = State::new(layout);
        chooser.is_choosing = true;
        chooser.next = None;
        chooser.start_nearest(app, path);
        chooser
    }

    /// Resolves `path`'s nearest existing SD folder off-thread.
    fn start_nearest(&mut self, app: &App, path: &str) {
        if path == Storage::Sd.root() || Storage::of(path) != Some(Storage::Sd) {
            self.open_folder(Storage::Sd.root().into());
            return;
        }
        let turn = self.next_folder_lane();
        let (storages, target) = (app.storages.clone(), path.to_string());
        if !self.folder_lane.start(app, move || FolderDone::Nearest { turn, path: nearest(&storages, &target) }) {
            self.open_folder(Storage::Sd.root().into());
            return;
        }
        self.poll_pending(app);
    }

    /// A opens, B up or out, Y chooses, X adds.
    pub fn choose_input(&mut self, frame: &Frame, keys: &Keys) -> Chose {
        self.poll_pending(frame.app);
        self.keep_in_reach(frame);
        self.sync(frame.app);
        if !self.is_listed && !self.folder_lane.is_free() {
            if keys.is_pressed(Key::B) || keys.is_pressed(files::CANCEL.key) {
                return Chose::Closed;
            }
            return Chose::Stay;
        }
        if self.opening().is_some() {
            if keys.is_pressed(Key::B) {
                self.cancel_listing();
            }
            return Chose::Stay;
        }
        let total = self.entries.len();
        self.file.step(keys.up_down, total, FILE_LIST_ROWS);
        self.file.page(keys.side, total, FILE_LIST_ROWS);
        if keys.is_pressed(Key::B) && self.can_go_up(frame) {
            self.go_up(frame);
        } else if keys.is_pressed(Key::B) || keys.is_pressed(files::CANCEL.key) {
            return Chose::Closed;
        } else if keys.is_pressed(files::USE_FOLDER.key) {
            return Chose::Chosen(self.dir.clone());
        } else if keys.is_pressed(files::NEW_FOLDER.key) {
            return Chose::Type(self.name_new(true));
        } else if let Some(name) = self.cursor_name().filter(|_| keys.is_pressed(Key::A)) {
            self.open_folder(self.path_of(&name));
        }
        Chose::Stay
    }

    /// A and B on the top screen's bottom line.
    pub fn choose_controls(&self) -> Vec<Control> {
        if self.shows_progress() {
            return vec![Control::named(&[Key::B], Label::ControlCancel)];
        }
        let open = (!self.entries.is_empty()).then(|| Control::named(&[Key::A], Label::ControlOpen));
        open.into_iter().chain([Control::named(&[Key::B], Label::ControlBack)]).collect()
    }

    /// The Files panel with the chooser's buttons; B always shows.
    pub fn choose_bottom(&self, frame: &Frame) -> Bottom {
        if let Some(bottom) = self.listing_bottom() {
            return bottom;
        }
        let primary = (!self.entries.is_empty()).then(|| language::string(Label::ControlOpen));
        let panel = self.panel(frame, &[]);
        Bottom::FilePanel(FilePanel { can_go_up: true, primary, acts: Acts::Choose, ..panel })
    }
}
