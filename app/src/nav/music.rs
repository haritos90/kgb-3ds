//! The Music tab: a folder's songs and the playing song.

mod cache;
mod collect;
mod cover;
mod enrich;
mod kept;
mod list;
mod notices;
mod options;
mod playing;
mod playlists;
mod reading;
mod resume;
mod screen;
#[cfg(test)]
mod tests;
mod views;

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use server::config::DEFAULT_MUSIC_VOLUME;
use server::music::cache::Cache as SongCache;
use server::music::folder::{Listing, ShallowRead};
use server::music::library::LibraryIndex;
use server::music::playlists::Playlists;
use server::music::queue::Track;
use server::music::resume::ResumeSource;
use server::paths;
use server::period::SLOW_LISTING;
use ui::Label;
use ui::model::{Key, MusicView, Search};
use ui::pace::Stamp;

use self::cache::FolderCache;
use self::collect::{Collected, Collecting, Launch, track_from_cache};
use self::cover::CoverLoader;
use self::enrich::{Enriched, ProgressState};
use self::options::{ListPage, ListView, Order};
use super::control::Control;
use super::cursor::RowCursor;
use super::files;
use super::{Ask, Frame, Lane};
use crate::app::App;
use crate::period::MUSIC_PLAY_WAIT as PLAY_WAIT;

const CHOOSE: [Control; 1] = [Control::named(&[Key::A], Label::ButtonChooseFolder)];
const TRY_AGAIN: [Control; 1] = [Control::named(&[Key::A], Label::ButtonTryAgain)];

/// A folder's shallow read, kept with its id and path.
type Read = (u64, String, io::Result<ShallowRead>);

/// A folder being opened while the current list stays shown.
pub(super) struct Opening {
    pub(super) folder: String,
    /// The folder just left, selected once its parent reads.
    pub(super) left: Option<String>,
    /// When the open started; slow reads show a notice.
    pub(super) started: Instant,
    /// Has passed `SLOW_LISTING` and shown the reading notice.
    pub(super) is_slow: bool,
}

/// The folder read currently running on the background lane.
pub(super) struct InFlight {
    pub(super) id: u64,
    pub(super) folder: String,
    /// Changed while reading; result must not be cached fresh.
    pub(super) is_stale: bool,
    pub(super) cancel: Arc<AtomicBool>,
}

/// Which page the tab shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    List,
    Playing,
}

/// What opened the system keyboard from the Music tab.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Typing {
    Chooser,
    Search,
    NewPlaylist { add_song: Option<String>, from_playing: bool },
    RenamePlaylist { id: String },
}

/// Identity of the overflowing mini-player plaque currently showing.
#[derive(Clone, PartialEq, Eq)]
pub struct MarqueeKey {
    path: String,
    title: String,
    is_resume: bool,
}

/// Whether startup title scanning has finished.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum TitleScan {
    #[default]
    Waiting,
    Done,
}

pub struct State {
    /// The folder shown: the music folder or one inside.
    folder: String,
    /// The music folder it lies in.
    root: String,
    /// The folder's rows; none until first read.
    listing: Option<Arc<Listing>>,
    /// The folder could not be read.
    is_missing: bool,
    reading: Lane<Read>,
    next_read: u64,
    in_flight: Option<InFlight>,
    /// Folder opening now; keeps current list until slow.
    opening: Option<Opening>,
    /// Read again once the read under way ends.
    is_stale: bool,
    /// Last startup title-scan readiness reported by `Nav`.
    title_scan: TitleScan,
    /// Monotonic navigation generation invalidating stale enrichment batches.
    generation: u64,
    enriching: Lane<Enriched>,
    enrich_cancel: Option<Arc<AtomicBool>>,
    progress: ProgressState,
    folders: FolderCache,
    songs: Arc<SongCache>,
    playlists: Arc<Playlists>,
    playlist_io: playlists::Io,
    library: Option<Arc<LibraryIndex>>,
    library_lane: Lane<views::LibraryRead>,
    library_scan: Option<views::LibraryScan>,
    library_freshness: views::LibraryFreshness,
    next_library: u64,
    music_view: MusicView,
    location: views::Location,
    view_rows: Vec<views::ViewRow>,
    view_revision: u64,
    cursor: RowCursor,
    search: Search,
    order: Order,
    view: ListView,
    list_page: ListPage,
    collecting: Lane<Collected>,
    next_collect: u64,
    collecting_info: Option<Collecting>,
    page: Page,
    /// The playing page's Options, at their cursor.
    options: Option<usize>,
    /// Playlist picker opened from Now Playing Options.
    playing_picker: Option<playlists::Picker>,
    /// Wait briefly after launching Play before leaving `Page::Playing`.
    awaiting_play: Option<Instant>,
    /// Live seek bar preview while dragging, 0 to 1000.
    seek_preview: Option<u16>,
    /// Last non-zero volume remembered across mute toggles.
    unmuted_volume: u8,
    covers: CoverLoader,
    resume: resume::Tracker,
    /// Overflowing plaque shown now and when it first appeared.
    marquee: Option<(MarqueeKey, Instant)>,
    chooser: Option<Box<files::State>>,
    typing: Option<Typing>,
}

impl Default for State {
    fn default() -> State {
        State {
            folder: String::new(),
            root: String::new(),
            listing: None,
            is_missing: false,
            reading: Lane::default(),
            next_read: 0,
            in_flight: None,
            opening: None,
            is_stale: false,
            title_scan: TitleScan::Waiting,
            generation: 0,
            enriching: Lane::default(),
            enrich_cancel: None,
            progress: ProgressState::default(),
            folders: FolderCache::default(),
            songs: Arc::default(),
            playlists: Arc::default(),
            playlist_io: playlists::Io::default(),
            library: None,
            library_lane: Lane::default(),
            library_scan: None,
            library_freshness: views::LibraryFreshness::Fresh,
            next_library: 0,
            music_view: MusicView::Folders,
            location: views::Location::Folders,
            view_rows: Vec::new(),
            view_revision: 0,
            cursor: RowCursor::default(),
            search: Search::default(),
            order: Order::default(),
            view: ListView::default(),
            list_page: ListPage::Browse,
            collecting: Lane::default(),
            next_collect: 0,
            collecting_info: None,
            page: Page::List,
            options: None,
            playing_picker: None,
            awaiting_play: None,
            seek_preview: None,
            unmuted_volume: DEFAULT_MUSIC_VOLUME,
            covers: CoverLoader::default(),
            resume: resume::Tracker::default(),
            marquee: None,
            chooser: None,
            typing: None,
        }
    }
}

impl State {
    /// Whether re-tapping Music jumps between Playing and List.
    pub fn can_toggle(&self, app: &App) -> bool {
        self.chooser.is_none()
            && app.music.refusal().is_none()
            && (self.page == Page::Playing || app.music.view().is_live())
    }

    /// Toggles between `Page::Playing` and `Page::List` on Music tab re-tap.
    pub fn toggle_page(&mut self, app: &App) {
        if !self.can_toggle(app) {
            return;
        }
        self.cancel_collect();
        self.cancel_resume_start();
        if self.page == Page::Playing {
            (self.page, self.options, self.playing_picker, self.awaiting_play, self.seek_preview) =
                (Page::List, None, None, None, None);
        } else if app.music.view().is_live() {
            (self.page, self.options, self.playing_picker, self.list_page, self.seek_preview) =
                (Page::Playing, None, None, ListPage::Browse, None);
        }
    }

    /// Updates live seek preview; true when it changed.
    pub fn set_seek_preview(&mut self, preview: Option<u16>) -> bool {
        let active =
            preview.filter(|_| self.page == Page::Playing && self.options.is_none() && self.playing_picker.is_none());
        std::mem::replace(&mut self.seek_preview, active) != active
    }

    /// Plays sibling audio files from Files and opens Playing.
    pub fn play_from_files(
        &mut self,
        app: &App,
        folder: &str,
        files: &[(String, u64, u64)],
        first: usize,
        now: Instant,
    ) {
        if let Some((name, _, _)) = files.get(first) {
            let selected = paths::join(folder, name);
            if app.music.live_path().as_deref().is_some_and(|live| paths::is_same(live, &selected)) {
                self.open_playing(now);
                return;
            }
        }
        let tracks: Vec<Track> = files
            .iter()
            .map(|(name, size, modified)| {
                track_from_cache(&self.songs, &paths::join(folder, name), name, *size, *modified)
            })
            .collect();
        self.launch_tracks(app, tracks, Launch::at(first, ResumeSource::Single), now);
    }

    /// Follows folder, reads, collects, and leaves a stopped player.
    pub fn prepare(&mut self, frame: &Frame, is_scanned: bool) -> Option<Ask> {
        self.keep_read(frame.app, is_scanned, true, frame.now);
        self.poll_collected(frame.app, frame.now);
        self.poll_resume(frame.app, frame.now);
        let view = frame.app.music.view();
        if view.is_live() || frame.app.music.refusal().is_some() || !frame.app.music.is_running() {
            self.awaiting_play = None;
        }
        let is_waiting = self.awaiting_play.is_some_and(|since| frame.now.saturating_duration_since(since) < PLAY_WAIT);
        if !is_waiting {
            self.awaiting_play = None;
        }
        if self.page == Page::Playing && !view.is_live() && !is_waiting {
            (self.page, self.options, self.playing_picker, self.seek_preview) = (Page::List, None, None, None);
        }
        let active = (self.page == Page::Playing).then(|| State::playing_path(frame)).flatten();
        self.covers.sync(frame.app, active.as_deref(), &self.root);
        self.chooser.as_mut()?.prepare(frame)
    }

    /// Whether the music folder holds nothing to list.
    fn is_empty(&self) -> bool {
        self.folder == self.root && (self.is_missing || self.listing.as_ref().is_some_and(|listing| listing.is_empty()))
    }

    fn rows(&self) -> usize {
        self.view.len()
    }

    /// Folds live library scan progress into the screen stamp.
    pub fn stamp(&self, stamp: Stamp) -> Stamp {
        if self.page == Page::List
            && self.is_library_view()
            && let Some(scan) = &self.library_scan
            && scan.root == self.root
        {
            return stamp
                .with(u64::from(scan.progress.phase() as u8))
                .with(scan.progress.discovered() as u64)
                .with(scan.progress.indexed() as u64)
                .with(scan.progress.total() as u64)
                .with(u64::from(scan.progress.revision()));
        }
        stamp.with(0)
    }

    /// Whether background work, play, or chooser moves on screen.
    pub fn is_moving(&self) -> bool {
        self.reading.has_result()
            || self.enriching.has_result()
            || self.collecting.has_result()
            || self.covers.has_result()
            || self.library_lane.has_result()
            || (self.page == Page::List
                && self.is_library_view()
                && self.library_scan.as_ref().is_some_and(|scan| scan.root == self.root && scan.has_unseen_update()))
            || self.playlist_io.is_moving()
            || self.resume.is_moving()
            || self.awaiting_play.is_some()
            || self.chooser.as_ref().is_some_and(|chooser| chooser.is_moving())
    }

    /// When an open or collection turns slow.
    pub fn until(&self) -> Option<Instant> {
        if let Some(chooser) = &self.chooser {
            return chooser.until();
        }
        let collecting =
            self.collecting_info.as_ref().filter(|info| !info.is_slow).map(|info| info.started + SLOW_LISTING);
        let opening = self
            .opening
            .as_ref()
            .filter(|opening| self.listing.is_some() && !opening.is_slow)
            .map(|opening| opening.started + SLOW_LISTING);
        let resuming = self.resume.until();
        [collecting, opening, resuming].into_iter().flatten().min()
    }

    /// Whether the Music tab opened the system keyboard.
    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Handles text from the keyboard for search, chooser, or playlists.
    pub fn typed(&mut self, app: &App, text: Option<String>) -> Option<Ask> {
        match self.typing.take()? {
            Typing::Chooser => self.chooser.as_mut()?.typed(app, text),
            Typing::Search => {
                if let Some(text) = text {
                    self.search_for(&text);
                }
                None
            }
            Typing::NewPlaylist { add_song, from_playing } => {
                if let Some(text) = text {
                    self.finish_new_playlist(app, &text, add_song, from_playing);
                }
                None
            }
            Typing::RenamePlaylist { id } => {
                if let Some(text) = text {
                    self.finish_rename_playlist(app, &id, &text);
                }
                None
            }
        }
    }

    /// The music folder or a subfolder, opened from Files.
    fn is_inside(&self) -> bool {
        self.folder != self.root
    }

    /// Up one folder, never above the music folder.
    fn go_up(&mut self, now: Instant) {
        if self.is_inside() {
            let left = paths::name(&self.folder).to_string();
            self.open(paths::parent(&self.folder).to_string(), Some(left), now);
        }
    }
}
