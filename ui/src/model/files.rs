//! The Files tab: list above, controls below.

use std::sync::Arc;

use super::Tone;
use crate::picture::Scale;

/// What a row is; picks its icon and colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    Folder,
    /// Something the console installs.
    Package,
    Archive,
    Picture,
    /// Text or a log, read on the top screen.
    Text,
    Other,
    /// More than one item.
    Several,
    /// A storage that is safe to change.
    Card,
    /// A NAND storage.
    Nand,
    /// A read-only storage of games: the card, save data.
    GameCard,
    /// A song the app plays.
    Audio,
    /// The song playing now.
    Playing,
    /// An artist group in the Music library.
    Artist,
    /// An album group in the Music library.
    Album,
    /// A user playlist in the Music library.
    Playlist,
    /// The built-in Favorites playlist.
    Favorite,
    /// Action row creating a new playlist.
    NewPlaylist,
}

/// One row of the list.
#[derive(Clone, PartialEq, Debug)]
pub struct FileEntry {
    pub kind: FileKind,
    pub name: String,
    /// A file's size, or a folder's item count.
    pub meta: String,
    /// Modification time, empty when hidden.
    pub date: String,
    pub is_marked: bool,
}

/// Free and total bytes of the card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Storage {
    pub free: u64,
    pub total: u64,
}

/// The folder shown on the top screen.
#[derive(Clone, PartialEq, Debug)]
pub struct FileList {
    /// Folder names from the root down.
    pub crumbs: Vec<String>,
    /// Item count and sort order, or what is selected.
    pub summary: String,
    pub summary_tone: Tone,
    /// Background enrichment is running for this folder.
    pub is_busy: bool,
    pub storage: Option<Storage>,
    pub focus: super::Focus,
    /// The search narrowing the folder; empty without one.
    pub search: String,
    /// Rows show tick boxes; a folder chooser's do not.
    pub has_ticks: bool,
    pub rows: super::List<FileEntry>,
}

/// A label with its value.
#[derive(Clone, PartialEq, Debug)]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub tone: Tone,
    /// A letter in its own colour before the label.
    pub mark: Option<Mark>,
}

/// A letter that stands for a state.
#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub letter: String,
    pub tone: Tone,
}

/// Room a preview is fitted into.
pub const PREVIEW_WIDTH: usize = 58;
pub const PREVIEW_HEIGHT: usize = 44;

/// A small picture of the selected file.
#[derive(Clone, PartialEq, Debug)]
pub struct Preview {
    pub width: usize,
    /// RGB565 rows, `width` pixels each.
    pub rows: Arc<[u16]>,
}

/// The selected item as the touch screen shows it.
#[derive(Clone, PartialEq, Debug)]
pub struct FileInfo {
    pub kind: FileKind,
    pub name: String,
    /// Such as "6 of 12".
    pub position: String,
    /// Size and date.
    pub detail: String,
    /// Up to three.
    pub facts: Vec<Fact>,
    pub preview: Option<Preview>,
}

/// Which browse view the Music tab shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MusicView {
    #[default]
    Folders,
    Artists,
    Albums,
    Playlists,
}

impl MusicView {
    pub const ALL: [MusicView; 4] = [MusicView::Folders, MusicView::Artists, MusicView::Albums, MusicView::Playlists];

    /// Its place in `ALL`.
    pub fn index(self) -> usize {
        MusicView::ALL.iter().position(|view| *view == self).unwrap_or_default()
    }
}

/// Which of the panel's Options, View and Select answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Acts {
    /// All three dimmed.
    None,
    /// Options alone, as on the game card's row.
    Options,
    All,
    /// A folder is chosen: Use folder, New folder, Cancel.
    Choose,
    /// Songs: view chips strip, mini-player, and Music controls.
    Songs(MusicView),
    /// Playlists root: view chips and options without Sort.
    SongsUnsorted(MusicView),
    /// Empty music folder: view chips, mini-player, and Choose folder.
    SongsEmpty,
}

impl Acts {
    pub fn has_options(self) -> bool {
        !matches!(self, Acts::None | Acts::SongsEmpty)
    }

    /// Whether the Y and SELECT slots answer.
    pub fn sorts(self) -> bool {
        matches!(self, Acts::All | Acts::Choose | Acts::Songs(_))
    }

    /// Whether the header shows the search control.
    pub fn searches(self) -> bool {
        matches!(self, Acts::All | Acts::Songs(_) | Acts::SongsUnsorted(_))
    }

    /// Active Music view when showing Songs.
    pub fn music_view(self) -> Option<MusicView> {
        match self {
            Acts::Songs(view) | Acts::SongsUnsorted(view) => Some(view),
            Acts::SongsEmpty => Some(MusicView::Folders),
            _ => None,
        }
    }
}

/// The mini-player plaque shown on Music browsing panels.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MiniPlayer {
    /// Song title.
    pub title: String,
    /// Metadata line below the title: artist, album, or time.
    pub detail: String,
    /// True only while sound actively plays.
    pub is_playing: bool,
    /// True for saved resume; false while live.
    pub is_resume: bool,
}

/// What a file panel's card says when `item` is none.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PanelEmpty {
    #[default]
    Folder,
    Loading,
}

/// The touch screen while browsing.
#[derive(Clone, PartialEq, Debug)]
pub struct FilePanel {
    /// None in an empty folder.
    pub item: Option<FileInfo>,
    /// Shows the B button that leaves the folder.
    pub can_go_up: bool,
    /// What X does to the item, when anything.
    pub primary: Option<String>,
    /// False shows the button dimmed, and A does nothing.
    pub is_primary_on: bool,
    /// The selection, under the buttons.
    pub status: String,
    pub status_tone: Tone,
    /// Tappable mini-player plaque on Music views.
    pub mini_player: Option<MiniPlayer>,
    /// Which of Options, View and Select answer.
    pub acts: Acts,
    /// What the clipboard holds, at the right.
    pub clipboard: String,
    /// Whether a search narrows the folder: its control clears it.
    pub is_searched: bool,
    /// Card fallback shown while no item is selected.
    pub empty: PanelEmpty,
}

/// One choice in a grid.
#[derive(Clone, PartialEq, Debug)]
pub struct Cell {
    pub label: String,
    /// Shown at the right, such as the sort order.
    pub value: String,
    pub is_enabled: bool,
    /// Marks the choice in use.
    pub is_current: bool,
    /// Ends with an arrow: a further choice follows.
    pub opens_more: bool,
    /// Drawn at the right in place of the value.
    pub switch: Option<super::Switch>,
}

/// Choices on the touch screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Grid {
    pub title: String,
    pub note: String,
    /// Two for actions, one for a list of choices.
    pub columns: usize,
    pub cells: Vec<Cell>,
    pub cursor: usize,
}

/// Everything known about one item.
#[derive(Clone, PartialEq, Debug)]
pub struct Properties {
    pub kind: FileKind,
    /// The whole name; it may wrap.
    pub name: String,
    pub position: String,
    /// Up to six.
    pub facts: Vec<Fact>,
}

/// The touch screen under a picture.
#[derive(Clone, PartialEq, Debug)]
pub struct PictureControls {
    pub name: String,
    /// Such as "7 of 12".
    pub position: String,
    /// Pixel size, type and file size.
    pub facts: Vec<String>,
    pub folder: String,
    pub has_previous: bool,
    pub has_next: bool,
    /// Whether X opens options here.
    pub has_options: bool,
    /// What Y switches; none when it changes nothing.
    pub switch: Option<PictureSwitch>,
    /// The zoom, when the picture can be zoomed.
    pub zoom: Option<Zooming>,
}

/// How far a picture is zoomed, and what shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Zooming {
    /// The size in percent; none while the picture is fitted.
    pub percent: Option<u32>,
    /// The picture's size in pixels.
    pub width: usize,
    pub height: usize,
    /// The part of the picture in the window.
    pub seen: Seen,
}

/// A part of a picture, by edges in its pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Seen {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

/// What Y switches on the picture shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PictureSwitch {
    /// Real size or fill; the scale shown.
    Scale(Scale),
    /// A picture of both screens: each on its own screen.
    Screens,
}

/// A picture's bottom screen, whole; a tap shows the controls.
#[derive(Clone, PartialEq, Debug)]
pub struct ShotScreen {
    /// The whole screen as RGB565 rows.
    pub rows: Arc<[u16]>,
}
