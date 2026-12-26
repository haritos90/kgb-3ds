//! Which files the library holds.

use super::LibrarySong;
use crate::paths;

/// Songs by the hash of their path, with their places.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Places(Box<[(u32, u32)]>);

impl Places {
    pub(super) fn of(songs: &[LibrarySong]) -> Places {
        let mut places: Vec<(u32, u32)> = (0..).zip(songs).map(|(at, song)| (hash(&song.track.path), at)).collect();
        places.sort_unstable();
        Places(places.into_boxed_slice())
    }

    /// Whether one of `songs` is the file `path`.
    pub(super) fn holds(&self, songs: &[LibrarySong], path: &str) -> bool {
        let wanted = hash(path);
        let first = self.0.partition_point(|&(hash, _)| hash < wanted);
        let alike = self.0[first..].iter().take_while(|&&(hash, _)| hash == wanted);
        alike.filter_map(|&(_, at)| songs.get(at as usize)).any(|song| paths::is_same(&song.track.path, path))
    }
}

/// FNV-1a over `path` as the card compares it.
fn hash(path: &str) -> u32 {
    const START: u32 = 0x811C_9DC5;
    let mix = |hash: u32, letter: u32| (hash ^ letter).wrapping_mul(0x0100_0193);
    if path.is_ascii() {
        path.bytes().fold(START, |hash, letter| mix(hash, u32::from(letter.to_ascii_lowercase())))
    } else {
        paths::folded(path).fold(START, |hash, letter| mix(hash, u32::from(letter)))
    }
}
