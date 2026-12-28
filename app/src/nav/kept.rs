//! How the lists and tab are kept across starts.

use server::config::Settings;
use server::state::UpdateNote;

use super::{Nav, notes, reader};
use crate::app::App;
use crate::update;

impl Nav {
    /// The views that the settings do not hold.
    pub(super) fn views(&self) -> String {
        let mut views = String::new();
        self.store.tell_views(&mut views);
        self.music.tell_view(&mut views);
        views
    }

    /// Stores how the lists are viewed once changed.
    pub(super) fn keep_views(&self, app: &App) {
        let (files, titles) = (self.files.layout(), self.titles.view());
        app.update_settings(|settings| (settings.files, settings.titles) = (files, titles));
        app.keep_views(self.views());
    }

    /// The open tab, as an update's note names it.
    pub fn tab_name(&self) -> &'static str {
        update::tab_name(self.tab)
    }

    /// Opens the tab an update's note was left on.
    pub fn restore(&mut self, note: &UpdateNote) {
        self.tab = update::noted_tab(note);
        self.store.enter_tab(self.tab);
    }

    /// Shows after a restart what changed since `from`.
    pub fn updated(&mut self, from: &str, settings: &Settings) {
        self.notes = Some(notes::Notes::after_update(from, reader::size(settings)));
    }
}
