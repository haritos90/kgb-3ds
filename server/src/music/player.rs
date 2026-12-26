//! The player: commands in, sound out, a view for screens.

mod feed;
mod types;
mod walk;

use super::decode::Decoders;
use super::queue::{Queue, Repeat};
use super::ring::Ring;
use super::{Format, frames_to_millis, millis_to_frames};
use crate::config::MAX_MUSIC_VOLUME;
use crate::platform::Fs;

pub use types::{
    Command, Event, FADE_IN_MILLIS, Hold, Output, PREVIOUS_WITHIN_MILLIS, RESUME_END_MARGIN_MILLIS, Start, Status,
    UPCOMING, View,
};
use walk::{Barren, Entry, OPENS_PER_TURN, Walk};

/// Direction walked when skipping unreadable tracks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Forward,
    Backward,
}

/// The song being decoded.
#[derive(Clone, Copy, Debug)]
pub(super) struct Feed {
    /// Stable track index in the queue's track list.
    pub(super) track: usize,
    /// Monotonic id for this started song instance.
    pub(super) song_seq: u64,
    /// Shuffled queue round this feed decodes from.
    pub(super) round: u64,
    /// Play slot in the queue when opened.
    pub(super) place: usize,
    pub(super) format: Format,
    /// Its next frame to decode.
    pub(super) next: u64,
}

/// The place the ears are at when no block plays.
#[derive(Clone, Copy, Debug)]
pub(super) struct Heard {
    /// Stable track index in the queue's track list.
    pub(super) track: usize,
    /// Monotonic id for this started song instance.
    pub(super) song_seq: u64,
    /// Shuffled queue round this track belongs to.
    pub(super) round: u64,
    pub(super) frame: u64,
    pub(super) format: Format,
}

/// Console shell and audio jack state.
#[derive(Clone, Copy, Debug)]
struct Hardware {
    is_lid_closed: bool,
    has_headphones: bool,
}

/// Persisted playback preferences kept across stops.
#[derive(Clone, Copy, Debug)]
struct Prefs {
    shuffle: bool,
    repeat: Repeat,
    volume: u8,
}

pub struct Player {
    pub(super) queue: Option<Queue>,
    pub(super) ring: Ring,
    pub(super) decoders: Decoders,
    pub(super) feed: Option<Feed>,
    /// The search for the next song, while none is open.
    walk: Option<Walk>,
    /// Songs this turn may still open.
    opens_left: usize,
    barren: Barren,
    /// The last song told to have refused a seek.
    unsought: Option<String>,
    /// Track index currently open in `decoders`.
    pub(super) open_track: Option<usize>,
    pub(super) heard: Option<Heard>,
    pub(super) status: Status,
    hardware: Hardware,
    prefs: Prefs,
    /// Monotonic counter for started song instances.
    next_seq: u64,
    /// The output's rate; none before the first song.
    pub(super) rate: Option<u32>,
    /// The output has been handed sound since the last clear.
    pub(super) is_primed: bool,
    /// First decoded block after start or seek fades in.
    pub(super) needs_fade: bool,
    pub(super) events: Vec<Event>,
}

const _: () = assert!(size_of::<Player>() <= 1024);

impl Default for Player {
    fn default() -> Player {
        Player::new()
    }
}

impl Player {
    pub fn new() -> Player {
        Player::starting(Start::default())
    }

    pub fn starting(start: Start) -> Player {
        Player {
            queue: None,
            ring: Ring::default(),
            decoders: Decoders::new(),
            feed: None,
            walk: None,
            opens_left: OPENS_PER_TURN,
            barren: Barren::default(),
            unsought: None,
            open_track: None,
            heard: None,
            status: Status::Stopped,
            hardware: Hardware { is_lid_closed: start.is_lid_closed, has_headphones: start.has_headphones },
            prefs: Prefs { shuffle: start.shuffle, repeat: start.repeat, volume: start.volume.min(MAX_MUSIC_VOLUME) },
            next_seq: 0,
            rate: None,
            is_primed: false,
            needs_fade: false,
            events: Vec::new(),
        }
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn underruns(&self) -> u32 {
        self.ring.underruns()
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Software volume as a 0.0..=1.0 ratio.
    pub fn volume_level(&self) -> f32 {
        f32::from(self.prefs.volume) / f32::from(MAX_MUSIC_VOLUME)
    }

    /// Forgets output-side rate state after output closes.
    pub fn output_reset(&mut self) {
        self.rate = None;
    }

    pub(super) fn alloc_seq(&mut self) -> u64 {
        self.next_seq = self.next_seq.wrapping_add(1);
        self.next_seq
    }

    /// Whether the speakers would sound under a closed lid.
    fn must_hold(&self) -> bool {
        self.hardware.is_lid_closed && !self.hardware.has_headphones
    }

    fn set_status(&mut self, status: Status, out: &mut dyn Output) {
        if status == Status::Playing && self.status != Status::Playing && self.ring.is_empty() {
            self.needs_fade = true;
        }
        self.status = status;
        out.set_paused(status != Status::Playing);
    }

    /// Retires finished blocks so `heard_now` stays current.
    pub(super) fn drain_played(&mut self, out: &dyn Output) {
        while let Some((_, piece)) = self.ring.playing().filter(|(block, _)| out.is_done(*block)) {
            self.ring.played();
            let frame = piece.start + piece.frames as u64;
            self.heard = Some(Heard {
                track: piece.track,
                song_seq: piece.song_seq,
                round: piece.round,
                frame,
                format: piece.format,
            });
            self.sync_playing();
        }
    }

    /// Commits any staged round now playing at ring front.
    pub(super) fn sync_playing(&mut self) {
        if let (Some(queue), Some((_, playing))) = (self.queue.as_mut(), self.ring.playing()) {
            queue.commit_round(playing.round);
            queue.go_track(playing.track);
        }
    }

    pub fn apply(&mut self, command: Command, fs: &dyn Fs, out: &mut dyn Output) {
        self.opens_left = OPENS_PER_TURN;
        self.drain_played(out);
        match command {
            Command::Play { tracks, first, seed, start_ms } => self.apply_play(tracks, first, seed, start_ms, fs, out),
            Command::Toggle => self.apply_toggle(out),
            Command::Next => self.apply_next(fs, out),
            Command::Previous => self.apply_previous(fs, out),
            Command::SeekBy(millis) => self.apply_seek_by(millis, fs, out),
            Command::SeekTo(permille) => self.apply_seek_to(permille, fs, out),
            Command::Shuffle => {
                let next = !self.prefs.shuffle;
                self.prefs.shuffle = next;
                self.reorder(fs, out, |queue| queue.set_shuffle(next));
            }
            Command::SetShuffle(next) => {
                if self.prefs.shuffle != next {
                    self.prefs.shuffle = next;
                    self.reorder(fs, out, |queue| queue.set_shuffle(next));
                }
            }
            Command::Repeat => {
                let next = self.prefs.repeat.next();
                self.prefs.repeat = next;
                self.reorder(fs, out, |queue| queue.set_repeat(next));
            }
            Command::Stop => self.stop(),
            Command::Lid { is_closed, has_headphones } => self.apply_lid(is_closed, has_headphones, out),
            Command::Suspend => {
                if self.status == Status::Playing {
                    self.set_status(Status::Paused(Hold::Asked), out);
                }
            }
            Command::Volume(level) => {
                self.prefs.volume = level.min(MAX_MUSIC_VOLUME);
                out.set_volume(self.volume_level());
            }
            Command::RemapPaths { from, to } => {
                if let Some(queue) = self.queue.as_mut() {
                    queue.remap_prefix(&from, &to);
                }
            }
        }
    }

    fn apply_play(
        &mut self,
        tracks: std::sync::Arc<[super::queue::Track]>,
        first: usize,
        seed: u64,
        start_ms: u64,
        fs: &dyn Fs,
        out: &mut dyn Output,
    ) {
        let mut queue = Queue::new(tracks, first, seed);
        queue.set_repeat(self.prefs.repeat);
        queue.set_shuffle(self.prefs.shuffle);
        self.queue = Some(queue);
        out.set_volume(self.volume_level());
        self.begin(Entry::Millis(start_ms), Step::Forward, fs, out);
        let status = if self.must_hold() { Status::Paused(Hold::Lid) } else { Status::Playing };
        if self.feed.is_some() || self.is_searching() {
            self.set_status(status, out);
        }
    }

    fn apply_toggle(&mut self, out: &mut dyn Output) {
        match self.status {
            Status::Playing => self.set_status(Status::Paused(Hold::Asked), out),
            Status::Paused(_) if self.must_hold() => {}
            Status::Paused(_) => self.set_status(Status::Playing, out),
            Status::Stopped => {}
        }
    }

    fn apply_next(&mut self, fs: &dyn Fs, out: &mut dyn Output) {
        if let (Some(heard), Some(queue)) = (self.heard_now(out), self.queue.as_mut()) {
            queue.go_track(heard.track);
        }
        match self.queue.as_mut().and_then(Queue::advance_skip) {
            Some(place) => self.start_at(place, Step::Forward, fs, out),
            None if self.queue.is_some() => self.stop(),
            None => {}
        }
    }

    fn apply_previous(&mut self, fs: &dyn Fs, out: &mut dyn Output) {
        if self.elapsed(out) > PREVIOUS_WITHIN_MILLIS {
            self.seek_to(0, fs, out);
            return;
        }
        if let (Some(heard), Some(queue)) = (self.heard_now(out), self.queue.as_mut()) {
            queue.go_track(heard.track);
        }
        if let Some(place) = self.queue.as_ref().map(Queue::back) {
            self.start_at(place, Step::Backward, fs, out);
        }
    }

    fn apply_seek_by(&mut self, millis: i64, fs: &dyn Fs, out: &mut dyn Output) {
        let (Some(heard), elapsed) = (self.heard_now(out), self.elapsed(out)) else { return };
        let target = elapsed.saturating_add_signed(millis);
        let frame = if millis < 0 && elapsed < millis.unsigned_abs() { 0 } else { target };
        self.seek_to(millis_to_frames(frame, heard.format.rate), fs, out);
    }

    fn apply_seek_to(&mut self, permille: u32, fs: &dyn Fs, out: &mut dyn Output) {
        let Some(heard) = self.heard_now(out) else { return };
        let Some(frames) = heard.format.frames else { return };
        let raw = (u128::from(frames) * u128::from(permille.min(1000)) / 1000) as u64;
        let frame = raw.min(feed::tail_frame(frames, heard.format.rate));
        self.seek_to(frame, fs, out);
    }

    fn apply_lid(&mut self, is_closed: bool, has_headphones: bool, out: &mut dyn Output) {
        let was_closed = self.hardware.is_lid_closed;
        let unplugged = self.hardware.has_headphones && !has_headphones;
        self.hardware = Hardware { is_lid_closed: is_closed, has_headphones };
        if unplugged && matches!(self.status, Status::Playing | Status::Paused(Hold::Lid)) {
            self.set_status(Status::Paused(Hold::Asked), out);
        } else if !was_closed && is_closed && !has_headphones && self.status == Status::Playing {
            self.set_status(Status::Paused(Hold::Lid), out);
        } else if self.status == Status::Paused(Hold::Lid) && !is_closed {
            self.set_status(Status::Playing, out);
        }
    }

    pub(super) fn drop_sound(&mut self, out: &mut dyn Output) {
        out.clear();
        self.ring.clear();
        self.is_primed = false;
    }

    /// Ends the list; its caller closes the output.
    pub(super) fn stop(&mut self) {
        self.ring.clear();
        self.is_primed = false;
        self.tell_failures();
        (self.feed, self.walk) = (None, None);
        self.open_track = None;
        self.decoders.close_all();
        self.queue = None;
        self.heard = None;
        self.rate = None;
        self.needs_fade = false;
        self.status = Status::Stopped;
    }

    /// The song and frame the ears are at now.
    pub(super) fn heard_now(&self, out: &dyn Output) -> Option<Heard> {
        match self.ring.playing() {
            Some((_, piece)) => Some(Heard {
                track: piece.track,
                song_seq: piece.song_seq,
                round: piece.round,
                frame: piece.start + out.heard().min(piece.frames) as u64,
                format: piece.format,
            }),
            None => self.heard,
        }
    }

    fn elapsed(&self, out: &dyn Output) -> u64 {
        self.heard_now(out).map_or(0, |heard| frames_to_millis(heard.frame, heard.format.rate))
    }

    pub(super) fn track_path(&self, track: usize) -> String {
        let Some(queue) = self.queue.as_ref() else { return String::new() };
        queue.tracks().get(track).map_or_else(String::new, |item| item.path.clone())
    }

    /// What the screens show now.
    pub fn view(&self, out: &dyn Output) -> View {
        let Some(queue) = self.queue.as_ref() else {
            return View {
                shuffle: self.prefs.shuffle,
                repeat: self.prefs.repeat,
                volume: self.prefs.volume,
                ..View::default()
            };
        };
        let heard = self.heard_now(out);
        let searched = self.walk.and_then(|_| queue.now());
        let now = heard.map(|heard| heard.track).or(searched);
        let place =
            heard.and_then(|heard| queue.slot_of(heard.track)).map_or(queue.place(), |slot| (slot, queue.place().1));
        let length = heard
            .and_then(|heard| heard.format.millis())
            .or_else(|| now.and_then(|track| queue.tracks().get(track)?.millis));
        View {
            status: self.status,
            tracks: Some(queue.tracks().clone()),
            now,
            place,
            elapsed: self.elapsed(out),
            length,
            format: heard.map(|heard| heard.format),
            shuffle: queue.shuffle(),
            repeat: queue.repeat(),
            next: upcoming(queue),
            volume: self.prefs.volume,
        }
    }
}

fn upcoming(queue: &Queue) -> [Option<usize>; UPCOMING] {
    let mut next = [None; UPCOMING];
    for (slot, track) in next.iter_mut().zip(queue.upcoming()) {
        *slot = Some(track);
    }
    next
}

#[cfg(test)]
mod tests;
