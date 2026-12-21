//! Music list sort modes, search filtering, and folder options.

use std::cmp::Ordering;
use std::time::Instant;

use server::music::folder::{Listing, Song, cmp_natural};
use server::paths;
use server::storage::Storage;
use ui::Label;
use ui::model::{Bottom, Cell, Grid, Key, MusicView, Search};

use super::list::{folder_songs_text, songs_count, summary_songs_text};
use super::playlists::{Picker, PlaylistTarget, SongTarget};
use super::views::GroupTarget;
use super::{Page, State};
use crate::language;
use crate::nav::control::Control;
use crate::nav::files::actions;
use crate::nav::{Effect, Frame, Keys};

/// One-column modal page opened from the Music list.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) enum ListPage {
    #[default]
    Browse,
    Options {
        cursor: usize,
    },
    SongOptions {
        target: SongTarget,
        cursor: usize,
    },
    GroupOptions {
        target: GroupTarget,
        cursor: usize,
    },
    PlaylistOptions {
        target: PlaylistTarget,
        cursor: usize,
    },
    PlaylistPicker(Picker),
    Sort {
        cursor: usize,
        from_options: bool,
    },
}

/// How songs on the Music list are ordered.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Sort {
    /// Album/track order as the folder read it.
    #[default]
    Default,
    /// Song title A–Z.
    Title,
    /// Artist name, then title.
    Artist,
    /// Song length, unknown lengths last.
    Length,
}

impl Sort {
    pub(super) fn label(self) -> &'static str {
        language::text(match self {
            Sort::Default => Label::ViewKeyTrack,
            Sort::Title => Label::ViewKeyTitle,
            Sort::Artist => Label::ViewKeyArtist,
            Sort::Length => Label::ViewKeyLength,
        })
    }

    pub(super) fn index(self) -> usize {
        match self {
            Sort::Default => 0,
            Sort::Title => 1,
            Sort::Artist => 2,
            Sort::Length => 3,
        }
    }
}

/// Sort key and direction for the Music list.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) struct Order {
    pub sort: Sort,
    pub is_descending: bool,
}

impl Order {
    pub(super) fn is_default(self) -> bool {
        self.sort == Sort::Default && !self.is_descending
    }

    /// Such as "Title ↑" or "Length ↓".
    pub(super) fn short_label(self) -> String {
        let way = if self.is_descending { Label::ViewOrderDescending } else { Label::ViewOrderAscending };
        language::fill(way, &[self.sort.label()])
    }

    fn direction_label(self) -> &'static str {
        language::text(if self.is_descending { Label::ViewDescending } else { Label::ViewAscending })
    }
}

/// Cached filtered & sorted index view into the current `Listing`.
#[derive(Default)]
pub(super) struct ListView {
    pub folders: Vec<usize>,
    pub songs: Vec<usize>,
    pub others: Vec<usize>,
}

impl ListView {
    pub(super) fn build(listing: &Listing, search: &Search, order: Order) -> ListView {
        let folders = listing
            .folders
            .iter()
            .enumerate()
            .filter(|(_, folder)| search.matches(&[&folder.name]))
            .map(|(i, _)| i)
            .collect();
        let mut songs: Vec<usize> = listing
            .songs
            .iter()
            .enumerate()
            .filter(|(_, song)| search.matches(&[&song.track.title, &song.track.detail, &song.name]))
            .map(|(i, _)| i)
            .collect();
        sort_song_indices(&mut songs, &listing.songs, order);
        let others = listing
            .others
            .iter()
            .enumerate()
            .filter(|(_, other)| search.matches(&[&other.name, other.format]))
            .map(|(i, _)| i)
            .collect();
        ListView { folders, songs, others }
    }

    pub(super) fn len(&self) -> usize {
        self.folders.len() + self.songs.len() + self.others.len()
    }
}

/// Sorts indices into `songs` according to `order`.
fn sort_song_indices(indices: &mut [usize], songs: &[Song], order: Order) {
    match order.sort {
        Sort::Default => {
            if order.is_descending {
                indices.reverse();
            }
        }
        Sort::Title => {
            indices.sort_by(|&left, &right| {
                let (first, second) = (&songs[left], &songs[right]);
                let cmp = cmp_natural(&first.track.title, &second.track.title)
                    .then_with(|| cmp_natural(&first.name, &second.name))
                    .then_with(|| first.name.cmp(&second.name));
                if order.is_descending { cmp.reverse() } else { cmp }
            });
        }
        Sort::Artist => {
            indices.sort_by(|&left, &right| {
                let (first, second) = (&songs[left], &songs[right]);
                let (a_left, a_right) = (first.artist.trim(), second.artist.trim());
                // Untagged tracks stay at the end regardless of direction.
                match (a_left.is_empty(), a_right.is_empty()) {
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    _ => {
                        let cmp = cmp_natural(a_left, a_right).then_with(|| a_left.cmp(a_right));
                        let directed = if order.is_descending { cmp.reverse() } else { cmp };
                        directed
                            .then_with(|| cmp_natural(&first.track.title, &second.track.title))
                            .then_with(|| cmp_natural(&first.name, &second.name))
                            .then_with(|| first.name.cmp(&second.name))
                    }
                }
            });
        }
        Sort::Length => {
            indices.sort_by(|&left, &right| {
                let (first, second) = (&songs[left], &songs[right]);
                // Unknown lengths stay at the end regardless of direction.
                match (first.track.millis, second.track.millis) {
                    (None, Some(_)) => Ordering::Greater,
                    (Some(_), None) => Ordering::Less,
                    (Some(m_left), Some(m_right)) => {
                        let cmp = m_left.cmp(&m_right);
                        let directed = if order.is_descending { cmp.reverse() } else { cmp };
                        directed
                            .then_with(|| cmp_natural(&first.track.title, &second.track.title))
                            .then_with(|| cmp_natural(&first.name, &second.name))
                    }
                    (None, None) => cmp_natural(&first.track.title, &second.track.title)
                        .then_with(|| cmp_natural(&first.name, &second.name)),
                }
            });
        }
    }
}

/// One cell of the Folder Options grid.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OptionChoice {
    PlayAll,
    ShuffleAll,
    Sort,
    MusicFolder,
}

const OPTION_CHOICES: [OptionChoice; 4] =
    [OptionChoice::PlayAll, OptionChoice::ShuffleAll, OptionChoice::Sort, OptionChoice::MusicFolder];

/// One cell of the Sort grid.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SortChoice {
    By(Sort),
    Direction,
}

const SORT_CHOICES: [SortChoice; 5] = [
    SortChoice::By(Sort::Default),
    SortChoice::By(Sort::Title),
    SortChoice::By(Sort::Artist),
    SortChoice::By(Sort::Length),
    SortChoice::Direction,
];

pub(super) const MODAL_CONTROLS: [Control; 2] =
    [Control::named(&[Key::A], Label::ControlChoose), Control::named(&[Key::B], Label::ControlBack)];

/// Display name for a folder, using SD for `/`.
pub(super) fn folder_label(folder: &str) -> String {
    let name = paths::name(folder);
    if name.is_empty() { language::string(Storage::Sd.label()) } else { name.to_string() }
}

impl State {
    /// Target `(path, label, count_text, is_playable)` for Play all.
    fn options_target(&self) -> (String, String, String, bool) {
        if self.music_view != MusicView::Folders {
            return (self.root.clone(), folder_label(&self.root), songs_count(0), false);
        }
        if let Some(super::list::Row::Folder(folder)) = self.row(self.cursor.cursor()) {
            let has_songs = !folder.state.is_counted() || folder.songs() > 0;
            return (
                paths::join(&self.folder, &folder.name),
                folder.name.clone(),
                folder_songs_text(folder.state),
                has_songs,
            );
        }
        let (total, any_pending, any_capped) = self.listing.as_deref().map_or((0, false, false), |listing| {
            (listing.song_count(), listing.has_pending_folders(), listing.has_capped_folders())
        });
        let has_songs = total > 0 || any_pending;
        let text = summary_songs_text(total, any_pending, any_capped);
        (self.folder.clone(), folder_label(&self.folder), text, has_songs)
    }

    pub(super) fn list_options_bottom(&self, cursor: usize) -> Bottom {
        let (_, note, count_text, has_songs) = self.options_target();
        let cell = |choice: &OptionChoice| match choice {
            OptionChoice::PlayAll => Cell {
                label: language::string(Label::ActionPlayAll),
                value: count_text.clone(),
                is_enabled: has_songs,
                is_current: false,
                opens_more: false,
                switch: None,
            },
            OptionChoice::ShuffleAll => Cell {
                label: language::string(Label::ActionShuffleAll),
                value: count_text.clone(),
                is_enabled: has_songs,
                is_current: false,
                opens_more: false,
                switch: None,
            },
            OptionChoice::Sort => Cell {
                label: language::string(Label::ActionSort),
                value: self.order.short_label(),
                is_enabled: true,
                is_current: false,
                opens_more: true,
                switch: None,
            },
            OptionChoice::MusicFolder => Cell {
                label: language::string(Label::SettingMusicFolder),
                value: self.root.clone(),
                is_enabled: true,
                is_current: false,
                opens_more: true,
                switch: None,
            },
        };
        Bottom::Grid(Grid {
            title: language::string(Label::HeadOptions),
            note,
            columns: 1,
            cells: OPTION_CHOICES.iter().map(cell).collect(),
            cursor,
        })
    }

    pub(super) fn list_options_input(&mut self, frame: &Frame, keys: &Keys, cursor: usize) -> Effect {
        if keys.is_pressed(Key::B) {
            self.list_page = ListPage::Browse;
            return Effect::None;
        }
        let cursor = actions::step(cursor, OPTION_CHOICES.len(), 1, keys.up_down, 0);
        let (target_path, _, _, has_songs) = self.options_target();
        let is_enabled = |i: &usize| match OPTION_CHOICES.get(*i) {
            Some(OptionChoice::PlayAll | OptionChoice::ShuffleAll) => has_songs,
            Some(OptionChoice::Sort | OptionChoice::MusicFolder) => true,
            None => false,
        };
        let chosen = keys.row.filter(is_enabled).or(keys.is_pressed(Key::A).then_some(cursor).filter(is_enabled));
        self.list_page = ListPage::Options { cursor: chosen.unwrap_or(cursor) };
        let Some(at) = chosen else { return Effect::None };
        match OPTION_CHOICES[at] {
            OptionChoice::PlayAll => {
                self.list_page = ListPage::Browse;
                self.start_collect(frame.app, target_path, false, frame.now);
            }
            OptionChoice::ShuffleAll => {
                self.list_page = ListPage::Browse;
                self.start_collect(frame.app, target_path, true, frame.now);
            }
            OptionChoice::Sort => {
                self.list_page = ListPage::Sort { cursor: self.order.sort.index(), from_options: true };
            }
            OptionChoice::MusicFolder => self.choose_folder(frame),
        }
        Effect::None
    }

    pub(super) fn sort_bottom(&self, cursor: usize) -> Bottom {
        let cell = |choice: &SortChoice| match choice {
            SortChoice::By(sort) => Cell {
                label: sort.label().to_string(),
                value: String::new(),
                is_enabled: true,
                is_current: *sort == self.order.sort,
                opens_more: false,
                switch: None,
            },
            SortChoice::Direction => Cell {
                label: language::string(Label::ViewOrder),
                value: self.order.direction_label().to_string(),
                is_enabled: true,
                is_current: false,
                opens_more: false,
                switch: None,
            },
        };
        Bottom::Grid(Grid {
            title: language::string(Label::HeadSort),
            note: language::string(Label::ViewNote),
            columns: 1,
            cells: SORT_CHOICES.iter().map(cell).collect(),
            cursor,
        })
    }

    pub(super) fn sort_input(&mut self, keys: &Keys, cursor: usize, from_options: bool) -> Effect {
        if keys.is_pressed(Key::B) {
            self.list_page = if from_options { ListPage::Options { cursor: 2 } } else { ListPage::Browse };
            return Effect::None;
        }
        let cursor = actions::step(cursor, SORT_CHOICES.len(), 1, keys.up_down, 0);
        let chosen = keys.row.filter(|i| *i < SORT_CHOICES.len()).or(keys.is_pressed(Key::A).then_some(cursor));
        self.list_page = ListPage::Sort { cursor: chosen.unwrap_or(cursor), from_options };
        let Some(at) = chosen else { return Effect::None };
        match SORT_CHOICES[at] {
            SortChoice::By(sort) if sort != self.order.sort => {
                self.order = Order { sort, is_descending: false };
                self.resort_keeping_cursor();
            }
            SortChoice::By(_) => {}
            SortChoice::Direction => {
                self.order.is_descending = !self.order.is_descending;
                self.resort_keeping_cursor();
            }
        }
        Effect::None
    }

    /// Opens the Sort grid directly from the list.
    pub(super) fn open_sort(&mut self) {
        self.list_page = ListPage::Sort { cursor: self.order.sort.index(), from_options: false };
    }

    /// Switches to `Page::Playing` and waits briefly for sound.
    pub(super) fn open_playing(&mut self, now: Instant) {
        self.cancel_collect();
        self.cancel_resume_start();
        self.page = Page::Playing;
        self.options = None;
        self.list_page = ListPage::Browse;
        self.playing_picker = None;
        self.chooser = None;
        self.seek_preview = None;
        self.awaiting_play = Some(now);
    }
}
