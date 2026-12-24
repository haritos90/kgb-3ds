//! What plays, its controls, and the tabs' moving signs.

use std::sync::Arc;

use crate::picture::Picture;

/// What follows the last song of the queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Repeat {
    Off,
    /// The queue starts again.
    Folder,
    Song,
}

/// A queued song, as the top screen lists it.
#[derive(Clone, PartialEq, Debug)]
pub struct Queued {
    pub name: String,
    /// Such as "3:12"; empty until read.
    pub length: String,
}

/// The top screen while a song plays or is paused.
#[derive(Clone, PartialEq, Debug)]
pub struct Playing {
    /// The tag's title, else the file name.
    pub title: String,
    /// Artist and album, joined; empty when untagged.
    pub detail: String,
    pub is_paused: bool,
    pub elapsed: String,
    pub length: String,
    /// Played part, 0 to 1000.
    pub permille: u32,
    /// Such as "MP3 · 320 kb/s".
    pub format: String,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Software volume, 0 to 100.
    pub volume: u8,
    /// Decoded album cover art, fitted to the cover box.
    pub cover: Option<Arc<Picture>>,
    /// Whether the playing song is in Favorites.
    pub is_favorite: bool,
    /// The next songs; the first few are shown.
    pub next: Vec<Queued>,
}

/// The touch screen under a playing song: controls alone.
#[derive(Clone, PartialEq, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct PlayerPanel {
    /// Such as "3 of 12".
    pub position: String,
    /// Where the seek bar's knob sits, 0 to 1000.
    pub permille: u32,
    /// Elapsed or previewed target time, such as "1:23".
    pub elapsed: String,
    /// Total song length, such as "3:18"; empty when unknown.
    pub length: String,
    /// Live drag position while scrubbing, 0 to 1000.
    pub seeking: Option<u16>,
    pub is_paused: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Software volume, 0 to 100.
    pub volume: u8,
    /// L and R act while screens are off.
    pub lid_keys: bool,
    /// Whether the queue has another song to step to.
    pub can_step: bool,
}

/// The tabs' moving signs and mini-player marquee.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct Flowing {
    /// Frames since the signs began to move.
    pub steps: u32,
    /// The server runs, which colours the first tab's arrows.
    pub is_serving: bool,
    pub has_jobs: bool,
    /// A song plays.
    pub has_song: bool,
    /// A long mini-player title scrolls.
    pub has_marquee: bool,
    /// Frames since the shown plaque title appeared.
    pub marquee_steps: u32,
}

impl Flowing {
    /// Nothing moves `steps` in; the server is off.
    const fn still(steps: u32) -> Flowing {
        Flowing { steps, is_serving: false, has_jobs: false, has_song: false, has_marquee: false, marquee_steps: 0 }
    }

    /// The server runs; nothing moves.
    pub fn serving() -> Flowing {
        Flowing { is_serving: true, ..Flowing::still(0) }
    }

    /// Jobs run `steps` in on a running server; nothing plays.
    pub fn jobs(steps: u32) -> Flowing {
        Flowing { is_serving: true, has_jobs: true, ..Flowing::still(steps) }
    }

    /// A song plays `steps` in; no jobs run.
    pub fn song(steps: u32) -> Flowing {
        Flowing { has_song: true, ..Flowing::still(steps) }
    }

    /// A mini-player title scrolls `steps` in; nothing else moves.
    pub fn marquee(steps: u32) -> Flowing {
        Flowing { has_marquee: true, marquee_steps: steps, ..Flowing::still(steps) }
    }
}
