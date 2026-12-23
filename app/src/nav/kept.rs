//! How the lists are viewed, kept across starts.

use super::Nav;
use crate::app::App;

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
}
