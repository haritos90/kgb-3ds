//! What open screens do once the saved playlists are read.

use server::failure::Failure;
use server::music::playlists::{Playlists, Refused, is_early};
use server::music::resume::ResumeSource;
use server::toast::Toast;
use ui::model::MusicView;

use super::toast_playlist_error;
use crate::app::App;
use crate::nav::music::options::ListPage;
use crate::nav::music::views::Location;
use crate::nav::music::{Page, State};

/// What `source` became if it named an early list.
fn lasting_source(source: &ResumeSource, playlists: &Playlists) -> Option<ResumeSource> {
    let ResumeSource::Playlist(id) = source else { return None };
    let was_early = is_early(id) && playlists.is_loaded();
    was_early.then(|| playlists.lasting_id(id).map_or(ResumeSource::Single, ResumeSource::Playlist))
}

impl State {
    /// Follows the load, once; true when a refusal was told.
    pub(in crate::nav::music) fn follow_load(&mut self, app: &App, is_shown: bool) -> bool {
        if self.playlist_io.knows_saved || !self.playlists.is_loaded() {
            return false;
        }
        self.playlist_io.knows_saved = true;
        self.follow_resume_source();
        let is_told = self.tell_refused(app);
        let was_open = self.leave_gone_lists();
        if was_open && is_shown && self.page == Page::List && !is_told {
            app.refusals.because(Toast::NotOpened, Failure::NotFound);
        }
        let is_picking = self.playing_picker.is_some() || matches!(self.list_page, ListPage::PlaylistPicker(_));
        self.keep_pickers();
        if self.music_view == MusicView::Playlists {
            self.resort_library_keeping_cursor();
        }
        self.playlist_io.has_undrawn = self.music_view == MusicView::Playlists || is_picking;
        is_told
    }

    /// Tells what could not be kept; START no longer counts.
    pub(super) fn tell_refused(&mut self, app: &App) -> bool {
        match self.playlists.take_refused() {
            None => return false,
            Some(Refused::Save(cause)) => app.refusals.because(Toast::PlaylistsNotSaved, cause),
            Some(Refused::Create(error)) => toast_playlist_error(app, Toast::NotCreated, error),
            Some(Refused::Edit(error)) => toast_playlist_error(app, Toast::NotChanged, error),
        }
        self.stay_open();
        true
    }

    /// Closes what is open on a list that is gone.
    fn leave_gone_lists(&mut self) -> bool {
        let held = match &self.list_page {
            ListPage::PlaylistOptions { target, .. } => Some(&target.id),
            ListPage::SongOptions { target, .. } => target.playlist_id.as_ref(),
            _ => None,
        };
        let is_held = held.is_some_and(|id| self.playlists.brief(id).is_none());
        if is_held {
            self.list_page = ListPage::Browse;
        }
        let Location::Playlist(id) = &self.location else { return is_held };
        if self.playlists.brief(id).is_some() {
            return is_held;
        }
        let id = self.playlists.lasting_id(id).unwrap_or_default();
        self.location = Location::Playlist(id);
        self.view_go_up();
        true
    }

    /// Keeps each open picker's cursor on its list.
    fn keep_pickers(&mut self) {
        let lists = self.user_lists();
        let listed = match &mut self.list_page {
            ListPage::PlaylistPicker(picker) => Some(picker),
            _ => None,
        };
        for picker in self.playing_picker.as_mut().into_iter().chain(listed) {
            let id = picker.on.take().and_then(|id| self.playlists.lasting_id(&id));
            picker.stand_on(id, &lists);
        }
    }

    /// Names the queue's list by its lasting ID.
    pub(in crate::nav::music) fn follow_resume_source(&mut self) {
        let playlists = self.playlists.clone();
        self.resume.follow_source(|source| lasting_source(source, &playlists));
    }
}
