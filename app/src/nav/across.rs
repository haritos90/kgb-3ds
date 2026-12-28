//! What one tab opens in another.

use std::time::Instant;

use ui::model::Tab;

use super::Nav;
use crate::app::App;

impl Nav {
    pub(super) fn show_file(&mut self, app: &mut App, path: &str) {
        self.enter(Tab::Files, app);
        self.files.show(path);
    }

    pub(super) fn show_in_homebrew(&mut self, app: &mut App, name: String) {
        self.enter(Tab::Homebrew, app);
        self.store.show_homebrew(name);
    }

    pub(super) fn show_homebrew_updates(&mut self, app: &mut App) {
        self.enter(Tab::Homebrew, app);
        self.store.show_homebrew_updates();
    }

    pub(super) fn show_in_store(&mut self, app: &mut App, id: u64) {
        self.enter(Tab::Store, app);
        self.store.show_game(id);
    }

    pub(super) fn play_audio(&mut self, app: &mut App, folder: &str, files: &[(String, u64, u64)], first: usize) {
        self.enter(Tab::Music, app);
        self.music.play_from_files(app, folder, files, first, Instant::now());
    }
}
