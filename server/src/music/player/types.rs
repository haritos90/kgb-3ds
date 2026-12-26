//! Player commands, view, output contract and startup options.

use std::io;
use std::sync::Arc;

use super::super::queue::{Repeat, Track};
use super::super::{Format, Frame};
use crate::config::{DEFAULT_MUSIC_VOLUME, MAX_MUSIC_VOLUME};

/// Previous goes back a song only this near its start.
pub const PREVIOUS_WITHIN_MILLIS: u64 = 3000;
/// Songs shown under Up next.
pub const UPCOMING: usize = 3;
/// Clickless fade-in duration on start and seek, in milliseconds.
pub const FADE_IN_MILLIS: u64 = 5;
/// Safety margin before a track's end when resuming.
pub const RESUME_END_MARGIN_MILLIS: u64 = 1000;

/// Where the decoded blocks go; the console's sound service.
pub trait Output {
    /// Block `block`'s frames, to fill.
    fn block(&mut self, block: usize) -> &mut [Frame];
    /// Plays the first `frames` of block `block`; false if refused.
    fn queue(&mut self, block: usize, frames: usize) -> bool;
    /// Whether block `block` has been played to its end.
    fn is_done(&self, block: usize) -> bool;
    /// Frames of the block playing now already heard.
    fn heard(&self) -> usize;
    fn set_rate(&mut self, rate: u32);
    fn set_paused(&mut self, paused: bool);
    /// Sets software gain from 0.0 (mute) to 1.0 (full).
    fn set_volume(&mut self, level: f32);
    /// Drops every queued block.
    fn clear(&mut self);
}

/// Why sound waits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Hold {
    /// By a press, headphone unplug, or HOME Menu.
    Asked,
    /// A closed lid, no headphones; opening plays on.
    Lid,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Status {
    #[default]
    Stopped,
    Playing,
    Paused(Hold),
}

#[derive(Clone, Debug)]
pub enum Command {
    /// Plays `tracks` from `first` at `start_ms`; `seed` mixes them.
    Play {
        tracks: Arc<[Track]>,
        first: usize,
        seed: u64,
        start_ms: u64,
    },
    /// Pauses, or plays on.
    Toggle,
    Next,
    Previous,
    /// Milliseconds back or ahead.
    SeekBy(i64),
    /// A place on the bar, 0 to 1000.
    SeekTo(u32),
    Shuffle,
    /// Sets shuffle explicitly without toggling.
    SetShuffle(bool),
    Repeat,
    Stop,
    Lid {
        is_closed: bool,
        has_headphones: bool,
    },
    /// The HOME Menu took over.
    Suspend,
    /// Software volume, 0 to 100.
    Volume(u8),
    /// Remaps queued track paths after a move or rename.
    RemapPaths {
        from: String,
        to: String,
    },
}

/// Something the log hears of.
#[derive(Debug)]
pub enum Event {
    Failed {
        path: String,
        cause: io::Error,
    },
    /// More songs in a row that failed, past those named.
    FailedMore {
        songs: usize,
    },
    /// The output ran dry before the song's end.
    Starved {
        path: String,
    },
}

/// Initial lid state and playback preferences for a new player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    pub is_lid_closed: bool,
    pub has_headphones: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: u8,
}

impl Default for Start {
    fn default() -> Start {
        Start {
            is_lid_closed: false,
            has_headphones: false,
            shuffle: false,
            repeat: Repeat::Off,
            volume: DEFAULT_MUSIC_VOLUME,
        }
    }
}

impl Start {
    /// Stopped view reflecting these preferences.
    pub fn initial_view(self) -> View {
        View {
            shuffle: self.shuffle,
            repeat: self.repeat,
            volume: self.volume.min(MAX_MUSIC_VOLUME),
            ..View::default()
        }
    }
}

/// What the screens read.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub status: Status,
    pub tracks: Option<Arc<[Track]>>,
    /// The song heard, as an index into `tracks`.
    pub now: Option<usize>,
    /// Its place in play order from zero, and the count.
    pub place: (usize, usize),
    pub elapsed: u64,
    pub length: Option<u64>,
    pub format: Option<Format>,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// The songs Next would reach, as indexes into `tracks`.
    pub next: [Option<usize>; UPCOMING],
    /// Software volume, 0 to 100.
    pub volume: u8,
}

impl Default for View {
    fn default() -> View {
        View {
            status: Status::Stopped,
            tracks: None,
            now: None,
            place: (0, 0),
            elapsed: 0,
            length: None,
            format: None,
            shuffle: false,
            repeat: Repeat::Off,
            next: [None; UPCOMING],
            volume: DEFAULT_MUSIC_VOLUME,
        }
    }
}

impl View {
    /// Sleep is refused only while sound plays.
    pub fn keeps_awake(&self) -> bool {
        self.status == Status::Playing
    }

    /// Something plays or waits paused.
    pub fn is_live(&self) -> bool {
        self.status != Status::Stopped
    }
}
