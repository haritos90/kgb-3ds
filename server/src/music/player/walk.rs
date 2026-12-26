//! Finds the next song that opens, few files a turn.

use std::io;

use super::super::decode::SEEK_BYTES_MAX;
use super::super::queue::Repeat;
use super::super::{Format, Kind, unsupported};
use super::feed::clamped_start_frame;
use super::{Event, Feed, Heard, Output, Player, Step};
use crate::platform::Fs;

/// Songs opened before the next look at the commands.
pub(super) const OPENS_PER_TURN: usize = 8;
/// Failed songs named in a row; the rest are counted.
const FAILURES_NAMED: usize = 8;

/// Halvings on the way to a place that answers.
const NEAR_TRIES: usize = 4;

/// Where the song that was asked for begins.
#[derive(Clone, Copy, Debug)]
pub(super) enum Entry {
    Frame(u64),
    Millis(u64),
}

impl Entry {
    fn frame_in(self, format: Format) -> u64 {
        match self {
            Entry::Frame(frame) => frame,
            Entry::Millis(millis) => clamped_start_frame(format, millis),
        }
    }
}

/// The search under way; it goes on turn by turn.
#[derive(Clone, Copy)]
pub(super) struct Walk {
    /// The queue's round and the place tried next.
    round: u64,
    place: usize,
    direction: Step,
    /// The track asked for; none when one simply follows.
    asked: Option<(usize, Entry)>,
}

/// Songs in a row that gave no sound.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Barren {
    /// All of them, with the song that played before.
    pub(super) songs: usize,
    failed: usize,
}

impl Player {
    /// Whether the next song is still being looked for.
    pub fn is_searching(&self) -> bool {
        self.walk.is_some()
    }

    /// Clears the output and looks from the queue's song on.
    pub(super) fn begin(&mut self, entry: Entry, direction: Step, fs: &dyn Fs, out: &mut dyn Output) {
        self.drop_sound(out);
        self.tell_failures();
        (self.feed, self.heard, self.walk) = (None, None, None);
        let Some(queue) = self.queue.as_mut() else { return };
        queue.clear_staged();
        let (round, place) = (queue.round(), queue.place().0);
        let Some(track) = queue.now() else { return self.stop() };
        self.barren.songs = 1;
        self.walk = Some(Walk { round, place, direction, asked: Some((track, entry)) });
        self.walk_on(fs);
    }

    /// Finds the song that follows `place` by itself.
    pub(super) fn follow(&mut self, last: (u64, usize, usize), fs: &dyn Fs) {
        let (round, place, track) = last;
        let next = self.queue.as_mut().and_then(|queue| queue.advance_staged(round, place, track));
        self.feed = None;
        self.walk = next.map(|(round, place)| Walk { round, place, direction: Step::Forward, asked: None });
        self.walk_on(fs);
    }

    /// Tries songs while this turn's share lasts.
    pub(super) fn walk_on(&mut self, fs: &dyn Fs) {
        while let Some(walk) = self.walk.filter(|_| self.opens_left > 0) {
            let Some((track, path)) = self.song_at(walk) else { return self.give_up(walk) };
            self.opens_left -= 1;
            match self.open(&path, fs) {
                Ok(format) => return self.arrive(walk, track, format),
                Err(cause) => self.count_failure(path, cause),
            }
            let Some(place) = self.place_past(walk) else { return self.give_up(walk) };
            self.walk = Some(Walk { place, ..walk });
            if let Some(queue) = self.queue.as_mut().filter(|_| walk.asked.is_some()) {
                queue.go(place);
            }
        }
    }

    /// Starts the search again, forwards in a new order.
    pub(super) fn search_anew(&mut self, is_new_order: bool) {
        if let (Some(walk), Some(queue)) = (self.walk.as_mut(), self.queue.as_ref()) {
            (walk.round, walk.place) = (queue.round(), queue.place().0);
            if is_new_order {
                walk.direction = Step::Forward;
            }
            self.barren.songs = 1;
        }
    }

    /// Names a song that failed, or only counts it.
    pub(super) fn count_failure(&mut self, path: String, cause: io::Error) {
        self.barren.songs += 1;
        self.barren.failed += 1;
        if self.barren.failed <= FAILURES_NAMED {
            self.events.push(Event::Failed { path, cause });
        }
    }

    /// Tells how many failures in a row were not named.
    pub(super) fn tell_failures(&mut self) {
        let songs = std::mem::take(&mut self.barren.failed).saturating_sub(FAILURES_NAMED);
        if songs > 0 {
            self.events.push(Event::FailedMore { songs });
        }
    }

    /// The song tried next; none once all were silent.
    fn song_at(&self, walk: Walk) -> Option<(usize, String)> {
        let queue = self.queue.as_ref().filter(|queue| self.barren.songs <= queue.place().1)?;
        let track = *queue.order_for(walk.round)?.get(walk.place)?;
        Some((track, self.track_path(track)))
    }

    fn place_past(&self, walk: Walk) -> Option<usize> {
        let queue = self.queue.as_ref()?;
        let (count, wraps) = (queue.place().1, queue.repeat() != Repeat::Off);
        match walk.direction {
            Step::Forward if walk.place + 1 < count => Some(walk.place + 1),
            Step::Forward => wraps.then_some(0),
            Step::Backward if walk.place > 0 => Some(walk.place - 1),
            Step::Backward => wraps.then_some(count.saturating_sub(1)),
        }
    }

    fn arrive(&mut self, walk: Walk, track: usize, format: Format) {
        self.walk = None;
        self.open_track = Some(track);
        let song_seq = self.alloc_seq();
        let mut feed = Feed { track, song_seq, round: walk.round, place: walk.place, format, next: 0 };
        if let Some((asked, entry)) = walk.asked {
            let frame = if asked == track { entry.frame_in(format) } else { 0 };
            if frame > 0 {
                feed.next = self.seek_near(track, format, frame);
            }
            self.heard = Some(Heard { track, song_seq, round: feed.round, frame: feed.next, format });
            self.needs_fade = true;
        }
        self.feed = Some(feed);
    }

    /// Seeks to `frame`, or near before it if refused.
    fn seek_near(&mut self, track: usize, format: Format, frame: u64) -> u64 {
        let decoder = self.decoders.of(format.codec);
        let mut left = SEEK_BYTES_MAX;
        let cause = match decoder.seek_within(frame, &mut left) {
            Ok(at) => return at,
            Err(cause) => cause,
        };
        // A refused seek leaves the decoder where it stood.
        let (mut stands, mut refused) = (0, frame);
        for _ in 0..NEAR_TRIES {
            let middle = stands + (refused - stands) / 2;
            match decoder.seek_within(middle, &mut left) {
                Ok(at) => stands = at,
                Err(_) => refused = middle,
            }
            if stands >= refused {
                break;
            }
        }
        self.tell_unsought(track, cause);
        stands
    }

    /// Nothing opens: stops, once what plays has ended.
    fn give_up(&mut self, walk: Walk) {
        self.walk = None;
        if walk.asked.is_some() {
            self.stop();
        }
    }

    pub(super) fn open(&mut self, path: &str, fs: &dyn Fs) -> io::Result<Format> {
        self.decoders.close_all();
        self.open_track = None;
        let Kind::Plays(codec) = Kind::of(path) else { return Err(unsupported()) };
        let file = fs.open(path)?;
        self.decoders.of(codec).open(file)
    }
}
