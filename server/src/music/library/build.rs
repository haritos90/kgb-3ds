//! Groups scanned songs into Artists and Albums.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::places::Places;
use super::{AlbumGroup, ArtistAlbum, ArtistGroup, LibraryIndex, LibrarySong};
use crate::music::folder::cmp_natural;

/// Compares two album songs by disc, track, title, name.
fn cmp_within_album(left: &LibrarySong, right: &LibrarySong) -> Ordering {
    let key = |song: &LibrarySong| {
        (song.disc.is_none() && song.number.is_none(), song.disc.unwrap_or(1), song.number.is_none(), song.number)
    };
    key(left)
        .cmp(&key(right))
        .then_with(|| cmp_natural(&left.track.title, &right.track.title))
        .then_with(|| cmp_natural(&left.name, &right.name))
        .then_with(|| left.name.cmp(&right.name))
}

/// Compares two songs of an artist: album, then disc/track/title.
fn cmp_within_artist(left: &LibrarySong, right: &LibrarySong) -> Ordering {
    left.album
        .is_empty()
        .cmp(&right.album.is_empty())
        .then_with(|| cmp_natural(&left.album, &right.album))
        .then_with(|| cmp_within_album(left, right))
}

/// Compares optional group names: named naturally first, unknown last.
fn cmp_group_name(left: &str, right: &str) -> Ordering {
    left.is_empty().cmp(&right.is_empty()).then_with(|| cmp_natural(left, right)).then_with(|| left.cmp(right))
}

/// Normalizes a tag key for case-insensitive grouping.
pub fn tag_key(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Grouping artist for a song: `album_artist`, else `artist`.
fn group_artist(song: &LibrarySong) -> &str {
    let album_artist = song.album_artist.trim();
    if album_artist.is_empty() { song.artist.trim() } else { album_artist }
}

/// Collision-free key combining two normalized strings.
fn pair_key(first: &str, second: &str) -> String {
    format!("{}:{first}{second}", first.len())
}

/// Groups `songs` into sorted Artists and Albums collections.
#[optimize(size)]
pub fn build(songs: Vec<LibrarySong>, is_capped: bool) -> LibraryIndex {
    let mut artist_map: HashMap<String, usize> = HashMap::new();
    let mut artists: Vec<(String, Vec<usize>)> = Vec::new();
    let mut known_album_artists: HashSet<String> = HashSet::new();
    for song in &songs {
        let al_key = tag_key(&song.album);
        let aa_key = tag_key(&song.album_artist);
        if !al_key.is_empty() && !aa_key.is_empty() {
            known_album_artists.insert(pair_key(&al_key, &aa_key));
        }
    }
    let mut album_map: HashMap<String, usize> = HashMap::new();
    let mut albums: Vec<(String, Vec<usize>)> = Vec::new();

    for (i, song) in songs.iter().enumerate() {
        let artist = group_artist(song);
        let a_key = tag_key(artist);
        let a_slot = *artist_map.entry(a_key).or_insert_with(|| {
            let slot = artists.len();
            artists.push((artist.to_string(), Vec::new()));
            slot
        });
        artists[a_slot].1.push(i);

        let al_key = tag_key(&song.album);
        let aa_key = if al_key.is_empty() {
            String::new()
        } else {
            let explicit = tag_key(&song.album_artist);
            if explicit.is_empty() {
                let track_artist = tag_key(&song.artist);
                let matches_known = known_album_artists.contains(&pair_key(&al_key, &track_artist));
                if matches_known { track_artist } else { String::new() }
            } else {
                explicit
            }
        };
        let al_slot = *album_map.entry(pair_key(&al_key, &aa_key)).or_insert_with(|| {
            let slot = albums.len();
            albums.push((song.album.trim().to_string(), Vec::new()));
            slot
        });
        albums[al_slot].1.push(i);
    }

    let mut artist_groups: Vec<ArtistGroup> = artists
        .into_iter()
        .map(|(name, mut indices)| {
            indices.sort_by(|&left, &right| cmp_within_artist(&songs[left], &songs[right]));
            let artist_albums = group_artist_albums(&songs, &indices);
            ArtistGroup { name, songs: indices, albums: artist_albums }
        })
        .collect();
    artist_groups.sort_by(|left, right| cmp_group_name(&left.name, &right.name));

    let mut album_groups: Vec<AlbumGroup> = Vec::with_capacity(albums.len());
    let mut various_slots: HashMap<String, usize> = HashMap::new();
    for (name, mut indices) in albums {
        let (artist, is_various) = album_artist(&songs, &indices);
        if is_various && artist.is_empty() {
            let key = tag_key(&name);
            if let Some(&slot) = various_slots.get(&key) {
                album_groups[slot].songs.extend(indices);
                album_groups[slot].songs.sort_by(|&left, &right| cmp_within_album(&songs[left], &songs[right]));
                continue;
            }
            various_slots.insert(key, album_groups.len());
        }
        indices.sort_by(|&left, &right| cmp_within_album(&songs[left], &songs[right]));
        album_groups.push(AlbumGroup { name, artist, is_various, songs: indices });
    }
    album_groups.sort_by(|left, right| {
        cmp_group_name(&left.name, &right.name)
            .then_with(|| cmp_group_name(&left.artist, &right.artist))
            .then_with(|| left.is_various.cmp(&right.is_various))
    });

    let places = Places::of(&songs);
    LibraryIndex { songs, artists: artist_groups, albums: album_groups, is_capped, places }
}

/// Groups one artist's songs by album, unknown album last.
fn group_artist_albums(songs: &[LibrarySong], indices: &[usize]) -> Vec<ArtistAlbum> {
    let mut map: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<ArtistAlbum> = Vec::new();
    for &i in indices {
        let album_name = songs[i].album.trim();
        let key = tag_key(album_name);
        let slot = *map.entry(key).or_insert_with(|| {
            let slot = out.len();
            out.push(ArtistAlbum { name: album_name.to_string(), songs: Vec::new() });
            slot
        });
        out[slot].songs.push(i);
    }
    for group in &mut out {
        group.songs.sort_by(|&left, &right| cmp_within_album(&songs[left], &songs[right]));
    }
    out.sort_by(|left, right| cmp_group_name(&left.name, &right.name));
    out
}

/// Shared artist of an album, or `(empty, true)` when mixed.
fn album_artist(songs: &[LibrarySong], indices: &[usize]) -> (String, bool) {
    let mut first: Option<(String, String)> = None;
    for &i in indices {
        let artist = group_artist(&songs[i]);
        if artist.is_empty() {
            continue;
        }
        let folded = tag_key(artist);
        if folded == "various artists" {
            return (String::new(), true);
        }
        match &first {
            None => first = Some((folded, artist.to_string())),
            Some((seen, _)) if *seen != folded => return (String::new(), true),
            Some(_) => {}
        }
    }
    match first {
        Some((_, display)) => (display, false),
        None => (String::new(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::pair_key;

    #[test]
    fn pair_key_avoids_delimiter_collisions() {
        assert_ne!(pair_key("a:b", "c"), pair_key("a", ":bc"));
        assert_ne!(pair_key("a\0b", "c"), pair_key("a", "\0bc"));
        assert_ne!(pair_key("1:a", "b"), pair_key("1", ":ab"));
        assert_ne!(pair_key("", "ab"), pair_key("a", "b"));
    }
}
