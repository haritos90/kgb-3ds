//! START waits for the playlists' save, to tell a failure.

use crate::app::App;
use crate::nav::music::State;
use crate::period::CLOSE_WAIT;

impl State {
    /// Whether START waits: a save or its word comes first.
    pub fn holds_closing(&mut self, app: &App) -> bool {
        if self.follow_load(app, false) || self.tell_refused(app) {
            return true;
        }
        // A failure told before keeps the next START from waiting.
        let is_told = self.playlists.is_unsaved(true);
        if is_told || !self.playlists.is_unsaved(false) {
            return false;
        }
        self.playlist_io.closing_since.get_or_insert(app.state.now());
        true
    }

    /// Whether the wait after START is over: the app closes.
    pub fn is_closing_due(&mut self, app: &App) -> bool {
        let Some(since) = self.playlist_io.closing_since else { return false };
        self.playlist_io.loading.take();
        self.playlist_io.saving.take();
        if self.follow_load(app, false) || self.tell_refused(app) {
            return false;
        }
        let is_over = app.state.now().saturating_duration_since(since) >= CLOSE_WAIT;
        if self.playlists.is_unsaved(false) && !is_over {
            self.flush_playlists_soon(app);
            return false;
        }
        self.playlist_io.closing_since = None;
        true
    }

    /// The last START no longer counts.
    pub fn stay_open(&mut self) {
        self.playlist_io.closing_since = None;
    }
}
