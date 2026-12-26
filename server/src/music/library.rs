//! Off-thread music library index grouped by Artists and Albums.

mod build;
mod places;
mod progress;
mod scan;
#[cfg(test)]
mod tests;

pub use build::{build, tag_key};
pub use progress::{LibraryProgress, ScanPhase};
pub use scan::{ScanControl, scan};

use super::Format;
use super::cache::{Cache as SongCache, Cached};
use super::folder::COUNT_DEPTH_MAX;
use super::queue::Track;
use super::tags::{Tags, title_or_name};
use crate::card::FOLDER_ENTRIES_MAX;
use crate::paths;

/// Between a song's artist and album in `Track::detail`.
const JOINER: &str = " · ";
/// Deepest subfolder level walked when indexing the library.
pub const DEPTH_MAX: usize = COUNT_DEPTH_MAX;
/// Most playable songs indexed across the music folder.
pub const TRACKS_MAX: usize = FOLDER_ENTRIES_MAX;

/// One playable song in the library or a playlist.
#[derive(Clone, PartialEq, Debug)]
pub struct LibrarySong {
    pub name: String,
    pub size: u64,
    pub track: Track,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub format: Option<Format>,
}

/// One album belonging to a single artist.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArtistAlbum {
    /// Display name; empty represents unknown album.
    pub name: String,
    /// Indices into `LibraryIndex::songs`, in disc/track order.
    pub songs: Vec<usize>,
}

/// One distinct artist across the music folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArtistGroup {
    /// Display name; empty represents unknown artist.
    pub name: String,
    /// Indices into `LibraryIndex::songs`, ordered by album/disc/track.
    pub songs: Vec<usize>,
    /// Distinct albums by this artist, unknown album last.
    pub albums: Vec<ArtistAlbum>,
}

/// One distinct album across the music folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AlbumGroup {
    /// Display name; empty represents unknown album.
    pub name: String,
    /// Shared artist name; empty when untagged or various.
    pub artist: String,
    /// True when multiple distinct non-empty artists appear.
    pub is_various: bool,
    /// Indices into `LibraryIndex::songs`, in disc/track order.
    pub songs: Vec<usize>,
}

/// Music library grouped by artists and albums.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct LibraryIndex {
    pub songs: Vec<LibrarySong>,
    pub artists: Vec<ArtistGroup>,
    pub albums: Vec<AlbumGroup>,
    pub is_capped: bool,
    places: places::Places,
}

impl LibraryIndex {
    /// Whether the file `path` is one of the songs.
    pub fn holds(&self, path: &str) -> bool {
        self.places.holds(&self.songs, path)
    }

    pub fn tracks_for(&self, indices: &[usize]) -> Vec<Track> {
        indices.iter().filter_map(|&i| self.songs.get(i)).map(|song| song.track.clone()).collect()
    }
}

/// Builds an immediate RAM-only index from songs already in `cache`.
pub fn seed_from_cache(root: &str, cache: &SongCache) -> Option<LibraryIndex> {
    let entries = cache.cached_under(root, TRACKS_MAX);
    if entries.is_empty() {
        return None;
    }
    let songs: Vec<LibrarySong> = entries
        .into_iter()
        .map(|(path, size, tags, format)| {
            let name = paths::name(&path).to_string();
            make_song(&path, name, size, tags, Some(format))
        })
        .collect();
    Some(build(songs, false))
}

/// Hydrates a `LibrarySong` from `cache` with zero SD I/O.
pub fn song_from_cache(path: &str, cache: &SongCache) -> LibrarySong {
    let name = paths::name(path).to_string();
    if let Some(Cached::Song { tags, format }) = cache.peek(path) {
        return make_song(path, name, 0, tags, Some(format));
    }
    let title = title_or_name(String::new(), &name);
    LibrarySong {
        name,
        size: 0,
        track: Track { path: path.to_string(), title, detail: String::new(), millis: None },
        artist: String::new(),
        album_artist: String::new(),
        album: String::new(),
        disc: None,
        number: None,
        format: None,
    }
}

/// Builds a `LibrarySong` from file metadata and tags.
pub(super) fn make_song(path: &str, name: String, size: u64, tags: Tags, format: Option<Format>) -> LibrarySong {
    let title = title_or_name(tags.title, &name);
    let detail = [tags.artist.as_str(), tags.album.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(JOINER);
    let track = Track { path: path.to_string(), title, detail, millis: format.and_then(|fmt| fmt.millis()) };
    LibrarySong {
        name,
        size,
        track,
        artist: tags.artist,
        album_artist: tags.album_artist,
        album: tags.album,
        disc: tags.disc,
        number: tags.track,
        format,
    }
}
