//! A folder as the Music list shows it.

mod count;
mod progressive;
mod sort;

use std::io;

use super::cache::{Cache, Cached, FolderCount};
use super::decode::probe;
use super::queue::Track;
use super::tags::Tags;
use super::{Codec, Format, Kind};
pub use crate::browse::COUNT_DEPTH_MAX;
use crate::card::FOLDER_ENTRIES_MAX;
use crate::paths::{join, stem};
use crate::platform::{Entry, Fs};

use self::count::count_songs;
pub use self::progressive::{ShallowRead, SongProbe, SongProbed, probe_batch, read_shallow};
pub use self::sort::{cmp_natural, sort_songs};

/// Between a song's artist and album.
const JOINER: &str = " · ";

/// Song count state for a subfolder row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FolderSongs {
    /// Not measured yet.
    Pending,
    /// Counting live in the background.
    Counting { songs: usize, is_capped: bool },
    /// Settled recursive count.
    Counted { songs: usize, is_capped: bool },
    /// Walk failed; stops retrying this visit.
    Failed,
}

impl FolderSongs {
    pub fn songs(self) -> usize {
        match self {
            FolderSongs::Pending | FolderSongs::Failed => 0,
            FolderSongs::Counting { songs, .. } | FolderSongs::Counted { songs, .. } => songs,
        }
    }

    pub fn is_capped(self) -> bool {
        match self {
            FolderSongs::Pending | FolderSongs::Failed => false,
            FolderSongs::Counting { is_capped, .. } | FolderSongs::Counted { is_capped, .. } => is_capped,
        }
    }

    pub fn is_counted(self) -> bool {
        matches!(self, FolderSongs::Counted { .. })
    }
}

/// A folder inside, with its recursive song count state.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Subfolder {
    pub name: String,
    pub state: FolderSongs,
    /// Needs background walk even when showing cached counts.
    pub needs_walk: bool,
}

impl Subfolder {
    pub fn counted(name: String, songs: usize, is_capped: bool) -> Subfolder {
        Subfolder { name, state: FolderSongs::Counted { songs, is_capped }, needs_walk: false }
    }

    pub fn songs(&self) -> usize {
        self.state.songs()
    }

    pub fn is_capped(&self) -> bool {
        self.state.is_capped()
    }

    pub fn is_known(&self) -> bool {
        self.state.is_counted() && !self.needs_walk
    }
}

/// A file that plays, probed or awaiting background tags.
#[derive(Clone, PartialEq, Debug)]
pub struct Song {
    pub name: String,
    pub size: u64,
    pub modified: u64,
    pub codec: Codec,
    pub track: Track,
    /// Its artist, from the tags.
    pub artist: String,
    /// Its album, from the tags.
    pub album: String,
    /// Its disc number on the album, from the tags.
    pub disc: Option<u32>,
    /// Its number on the album, from the tags.
    pub number: Option<u32>,
    /// Probed audio format; none while awaiting tags.
    pub format: Option<Format>,
}

impl Song {
    pub fn is_probed(&self) -> bool {
        self.format.is_some()
    }
}

/// A sound file that does not play: its format's name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Unplayable {
    pub name: String,
    pub size: u64,
    pub format: &'static str,
}

/// Folders, songs in album order, then unplayable files.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Listing {
    pub folders: Vec<Subfolder>,
    pub songs: Vec<Song>,
    pub others: Vec<Unplayable>,
}

impl Listing {
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty() && self.songs.is_empty() && self.others.is_empty()
    }

    /// Total rows the list shows.
    pub fn row_count(&self) -> usize {
        self.folders.len() + self.songs.len() + self.others.len()
    }

    /// Playable songs here and inside nested folders.
    pub fn song_count(&self) -> usize {
        let nested = self.folders.iter().map(Subfolder::songs).fold(0usize, usize::saturating_add);
        self.songs.len().saturating_add(nested)
    }

    /// Whether any subfolder count is still pending or ticking.
    pub fn has_pending_folders(&self) -> bool {
        self.folders.iter().any(|folder| !folder.state.is_counted())
    }

    /// Whether any subfolder hit the entry cap.
    pub fn has_capped_folders(&self) -> bool {
        self.folders.iter().any(Subfolder::is_capped)
    }

    /// Whether any song still needs background tag probing.
    pub fn has_unprobed_songs(&self) -> bool {
        self.songs.iter().any(|song| !song.is_probed())
    }

    /// Whether background enrichment still has work here.
    pub fn needs_enrichment(&self) -> bool {
        self.has_unprobed_songs() || self.folders.iter().any(|folder| folder.needs_walk)
    }

    /// The songs as one queue, in list order.
    pub fn tracks(&self) -> Vec<Track> {
        self.songs.iter().map(|song| song.track.clone()).collect()
    }
}

/// Whether `name` has a playable audio file extension.
pub fn is_playable_name(name: &str) -> bool {
    matches!(Kind::of(name), Kind::Plays(_))
}

/// A visible folder or sound file, which makes a row.
pub(super) fn is_row(entry: &Entry) -> bool {
    !entry.is_concealed() && (entry.is_folder || !matches!(Kind::of(&entry.name), Kind::NotSound))
}

/// First rows of `path` and whether more waited past cap.
fn entries(fs: &dyn Fs, path: &str) -> io::Result<(Vec<Entry>, bool)> {
    let mut found = Vec::new();
    let mut is_capped = false;
    fs.list(path, &mut |entry| {
        if is_row(&entry) {
            if found.len() >= FOLDER_ENTRIES_MAX {
                is_capped = true;
                return false;
            }
            found.push(entry);
        }
        true
    })?;
    Ok((found, is_capped))
}

/// Builds a playable row from probed `tags` and `format`.
pub(super) fn build_song(path: &str, entry: Entry, tags: Tags, format: Format) -> Song {
    let title = if tags.title.is_empty() { stem(&entry.name).to_string() } else { tags.title };
    let named = [tags.artist.as_str(), tags.album.as_str()].into_iter().filter(|part| !part.is_empty());
    let detail = named.collect::<Vec<_>>().join(JOINER);
    let track = Track { path: path.to_string(), title, detail, millis: format.millis() };
    Song {
        name: entry.name,
        size: entry.size,
        modified: entry.mtime.unwrap_or(0),
        codec: format.codec,
        track,
        artist: tags.artist,
        album: tags.album,
        disc: tags.disc,
        number: tags.track,
        format: Some(format),
    }
}

/// A song's facts from `cache` or its head.
fn song(
    fs: &dyn Fs,
    path: &str,
    mut entry: Entry,
    codec: Codec,
    cache: Option<&Cache>,
    give_way: &dyn Fn(),
) -> Result<Song, Unplayable> {
    let modified = entry.mtime.unwrap_or(0);
    if let Some(cached) = cache.and_then(|cache| cache.find(path, entry.size, modified)) {
        match cached {
            Cached::Song { tags, format } if format.codec == codec => {
                return Ok(build_song(path, entry, tags, format));
            }
            Cached::Unplayable { format } if format == codec.name() => {
                return Err(Unplayable { name: entry.name, size: entry.size, format });
            }
            Cached::Song { .. } | Cached::Unplayable { .. } => {}
        }
    }
    give_way();
    let epoch = cache.map(Cache::epoch);
    let Ok(mut file) = fs.open(path) else {
        return Err(Unplayable { name: entry.name, size: entry.size, format: codec.name() });
    };
    let probed = probe(codec, file.as_mut());
    drop(file);
    match probed {
        Ok((format, tags)) => {
            let stored_mtime = if modified == 0 { fs.mtime(path).unwrap_or(0) } else { modified };
            entry.mtime = Some(stored_mtime);
            if let (Some(cache), Some(since)) = (cache, epoch) {
                cache.put_if_current(
                    path.to_string(),
                    entry.size,
                    stored_mtime,
                    Cached::Song { tags: tags.clone(), format },
                    since,
                );
            }
            Ok(build_song(path, entry, tags, format))
        }
        Err(error) => {
            let is_bad = matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::Unsupported | io::ErrorKind::UnexpectedEof
            );
            if is_bad && let (Some(cache), Some(since)) = (cache, epoch) {
                let stored_mtime = if modified == 0 { fs.mtime(path).unwrap_or(0) } else { modified };
                cache.put_if_current(
                    path.to_string(),
                    entry.size,
                    stored_mtime,
                    Cached::Unplayable { format: codec.name() },
                    since,
                );
            }
            Err(Unplayable { name: entry.name, size: entry.size, format: codec.name() })
        }
    }
}

fn read_with(fs: &dyn Fs, path: &str, cache: Option<&Cache>, give_way: &dyn Fn()) -> io::Result<Listing> {
    let epoch = cache.map(Cache::epoch);
    let (found, rows_capped) = entries(fs, path)?;
    let mut listing = Listing::default();
    let mut direct_playable = 0usize;
    let mut any_count_failed = false;
    for entry in found {
        let inside = join(path, &entry.name);
        if entry.is_folder {
            let counted = count_songs(fs, &inside, entry.mtime.unwrap_or(0), cache, give_way);
            any_count_failed |= counted.failed;
            listing.folders.push(Subfolder::counted(entry.name, counted.count.songs, counted.count.is_capped));
            continue;
        }
        match Kind::of(&entry.name) {
            Kind::Plays(codec) => {
                direct_playable += 1;
                match song(fs, &inside, entry, codec, cache, give_way) {
                    Ok(song) => listing.songs.push(song),
                    Err(other) => listing.others.push(other),
                }
            }
            Kind::Unsupported(format) => listing.others.push(Unplayable { name: entry.name, size: entry.size, format }),
            Kind::NotSound => {}
        }
    }
    listing
        .folders
        .sort_by(|left, right| cmp_natural(&left.name, &right.name).then_with(|| left.name.cmp(&right.name)));
    sort_songs(&mut listing.songs);
    listing.others.sort_by(|left, right| cmp_natural(&left.name, &right.name).then_with(|| left.name.cmp(&right.name)));
    if !any_count_failed
        && !rows_capped
        && let (Some(cache), Some(since)) = (cache, epoch)
    {
        let nested = listing.folders.iter().map(Subfolder::songs).fold(0usize, usize::saturating_add);
        let total = direct_playable.saturating_add(nested);
        let is_capped = total > FOLDER_ENTRIES_MAX || listing.has_capped_folders();
        cache.reconcile_folder_count(path, FolderCount { songs: total.min(FOLDER_ENTRIES_MAX), is_capped }, since);
    }
    Ok(listing)
}

/// Reads songs' heads and folders' counts, giving way before each.
pub fn read(fs: &dyn Fs, path: &str, give_way: &dyn Fn()) -> io::Result<Listing> {
    read_with(fs, path, None, give_way)
}

/// Reads songs' heads through `cache`, saving once enough changes collect.
pub fn read_cached(fs: &dyn Fs, path: &str, cache: &Cache, give_way: &dyn Fn()) -> io::Result<Listing> {
    if !cache.is_loaded() {
        give_way();
        cache.load(fs);
    }
    let listing = read_with(fs, path, Some(cache), give_way)?;
    if cache.should_save() {
        give_way();
        cache.save_quiet(fs);
    }
    Ok(listing)
}

#[cfg(test)]
mod tests;
