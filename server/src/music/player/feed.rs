//! Decoding, buffering, seeking and queue reordering for `Player`.

use std::io;

use super::super::queue::Queue;
use super::super::ring::{BLOCK_FRAMES, Piece};
use super::super::{Format, Frame, millis_to_frames};
use super::walk::{Entry, OPENS_PER_TURN};
use super::{Event, FADE_IN_MILLIS, Feed, Heard, Output, Player, RESUME_END_MARGIN_MILLIS, Status, Step};
use crate::failure::Failure;
use crate::platform::Fs;

/// Opens of a refused seek: that song, then the next.
const OPENS_TO_SEEK: usize = 2;

impl Player {
    /// Plays from place `place`, keeping the status.
    pub(super) fn start_at(&mut self, place: usize, direction: Step, fs: &dyn Fs, out: &mut dyn Output) {
        if let Some(queue) = self.queue.as_mut() {
            queue.go(place);
        }
        self.begin(Entry::Frame(0), direction, fs, out);
    }

    /// Changes queue order and flushes mismatched pre-buffered tracks.
    pub(super) fn reorder(&mut self, fs: &dyn Fs, out: &mut dyn Output, change: impl FnOnce(&mut Queue)) {
        let heard = self.heard_now(out);
        let Some(queue) = self.queue.as_mut() else { return };
        if let Some(heard) = heard {
            queue.go_track(heard.track);
        }
        let was_shuffled = queue.shuffle();
        change(queue);
        let is_new_order = queue.shuffle() != was_shuffled;
        let Some(heard) = heard else { return self.search_anew(is_new_order) };
        self.walk = None;
        let Some(new_place) = queue.go_track(heard.track) else { return };
        let current_round = queue.round();
        let next_slot = queue.after(new_place);
        let expected_next = next_slot.and_then(|slot| queue.track_at(slot));
        let (future, mismatch) = self.future_buffered(heard.song_seq, current_round);
        if let Some((_, next_track)) = future {
            if mismatch || expected_next != Some(next_track) || self.feed.is_none() {
                self.begin(Entry::Frame(heard.frame), Step::Forward, fs, out);
            } else if let (Some(feed), Some(slot)) = (self.feed.as_mut(), next_slot)
                && feed.song_seq != heard.song_seq
            {
                feed.place = slot;
                feed.round = current_round;
            }
            return;
        }
        if let Some(feed) = self.feed.as_mut() {
            feed.place = new_place;
            feed.round = current_round;
        } else if expected_next.is_some() {
            self.barren.songs = 1;
            self.follow((current_round, new_place, heard.track), fs);
        }
    }

    /// Inspects buffered pieces and feed beyond `current_seq`.
    fn future_buffered(&self, current_seq: u64, current_round: u64) -> (Option<(u64, usize)>, bool) {
        let mut future: Option<(u64, usize)> = None;
        let mut mismatch = false;
        for (_, piece) in self.ring.waiting() {
            if piece.song_seq != current_seq {
                if piece.round != current_round {
                    mismatch = true;
                }
                match future {
                    None => future = Some((piece.song_seq, piece.track)),
                    Some((seq, _)) if seq == piece.song_seq => {}
                    Some(_) => mismatch = true,
                }
            }
        }
        if let Some(feed) = self.feed
            && feed.song_seq != current_seq
        {
            if feed.round != current_round {
                mismatch = true;
            }
            match future {
                None => future = Some((feed.song_seq, feed.track)),
                Some((seq, _)) if seq == feed.song_seq => {}
                Some(_) => mismatch = true,
            }
        }
        (future, mismatch)
    }

    /// Seeks within the heard track; a damaged one plays on.
    fn seek_in_track(&mut self, heard: Heard, place: Option<usize>, frame: u64, fs: &dyn Fs, out: &mut dyn Output) {
        if self.open_track == Some(heard.track) {
            match self.decoders.of(heard.format.codec).seek(frame) {
                Ok(at) => return self.stand_at(heard, place, at, out),
                Err(cause) if Failure::carried(&cause) == Some(Failure::SongDamaged) => {
                    return self.tell_unsought(heard.track, cause);
                }
                Err(_) => {}
            }
        } else if self.opens_left >= OPENS_TO_SEEK {
            return self.seek_back(heard, place, frame, fs, out);
        }
        self.begin(Entry::Frame(frame), Step::Forward, fs, out);
    }

    /// Seeks in a song no longer open, or plays on.
    fn seek_back(&mut self, heard: Heard, place: Option<usize>, frame: u64, fs: &dyn Fs, out: &mut dyn Output) {
        let cause = match self.open_at(heard.track, frame, fs) {
            Ok((format, at)) => return self.stand_at(Heard { format, ..heard }, place, at, out),
            Err(cause) => cause,
        };
        self.tell_unsought(heard.track, cause);
        let Some(feed) = self.feed else { return };
        match self.open_at(feed.track, feed.next, fs) {
            Ok((_, at)) => self.feed = Some(Feed { next: at, ..feed }),
            Err(cause) => {
                self.count_failure(self.track_path(feed.track), cause);
                self.follow((feed.round, feed.place, feed.track), fs);
            }
        }
    }

    /// Opens `track` at `frame`, whatever is open now.
    fn open_at(&mut self, track: usize, frame: u64, fs: &dyn Fs) -> io::Result<(Format, u64)> {
        self.opens_left -= 1;
        let format = self.open(&self.track_path(track), fs)?;
        let at = self.decoders.of(format.codec).seek(frame)?;
        self.open_track = Some(track);
        Ok((format, at))
    }

    /// Tells a refused seek, once per song.
    pub(super) fn tell_unsought(&mut self, track: usize, cause: io::Error) {
        let path = self.track_path(track);
        if self.unsought.as_ref() != Some(&path) {
            self.unsought = Some(path.clone());
            self.events.push(Event::Failed { path, cause });
        }
    }

    /// Drops the waiting sound and goes on from `at`.
    fn stand_at(&mut self, heard: Heard, place: Option<usize>, at: u64, out: &mut dyn Output) {
        self.drop_sound(out);
        if let Some(queue) = self.queue.as_mut() {
            queue.clear_staged();
        }
        self.walk = None;
        self.feed = Some(Feed {
            track: heard.track,
            song_seq: heard.song_seq,
            round: heard.round,
            place: place.unwrap_or(0),
            format: heard.format,
            next: at,
        });
        self.heard = Some(Heard { frame: at, ..heard });
        self.needs_fade = true;
    }

    /// Moves within the song; past its end advances or clamps.
    pub(super) fn seek_to(&mut self, frame: u64, fs: &dyn Fs, out: &mut dyn Output) {
        let Some(heard) = self.heard_now(out) else { return };
        let is_past = heard.format.frames.is_some_and(|frames| frame >= frames);
        let place = self.queue.as_mut().and_then(|queue| queue.go_track(heard.track));
        if !is_past {
            return self.seek_in_track(heard, place, frame, fs, out);
        }
        if let Some(next) = place.and_then(|slot| self.queue.as_mut()?.advance(slot, heard.track)) {
            return self.start_at(next, Step::Forward, fs, out);
        }
        // Final track with Repeat::Off stays live near its end.
        let Some(frames) = heard.format.frames else { return };
        let clamped = tail_frame(frames, heard.format.rate);
        if heard.frame < clamped {
            self.seek_in_track(heard, place, clamped, fs, out);
        }
    }

    /// Plays on after the turn's commands, which it ends.
    pub fn step(&mut self, fs: &dyn Fs, out: &mut dyn Output) {
        self.play_on(fs, out);
        self.opens_left = OPENS_PER_TURN;
    }

    /// Hands played blocks back and fills the free ones.
    fn play_on(&mut self, fs: &dyn Fs, out: &mut dyn Output) {
        self.drain_played(out);
        let is_playing = self.status == Status::Playing;
        if let Some(feed) = self.feed.filter(|_| is_playing && self.is_primed && self.ring.is_empty()) {
            self.ring.starved();
            self.events.push(Event::Starved { path: self.track_path(feed.track) });
        }
        self.walk_on(fs);
        if self.status != Status::Playing {
            return;
        }
        self.fill(fs, out);
        self.sync_playing();
        if self.feed.is_none() && !self.is_searching() && self.ring.is_empty() {
            self.stop();
        }
    }

    fn fill(&mut self, fs: &dyn Fs, out: &mut dyn Output) {
        while let (Some(block), Some(feed)) = (self.ring.free(), self.feed) {
            if self.rate != Some(feed.format.rate) {
                if !self.ring.is_empty() {
                    // The output drains before the rate changes.
                    self.is_primed = false;
                    return;
                }
                out.set_rate(feed.format.rate);
                self.rate = Some(feed.format.rate);
            }
            let read = self.decoders.of(feed.format.codec).read(&mut out.block(block)[..BLOCK_FRAMES]);
            match read {
                Ok(0) => {
                    self.barren.songs += 1;
                    self.follow((feed.round, feed.place, feed.track), fs);
                }
                Ok(frames) => {
                    self.tell_failures();
                    self.barren.songs = 0;
                    if self.needs_fade {
                        fade_in(&mut out.block(block)[..frames], feed.format.rate);
                    }
                    if !out.queue(block, frames) {
                        self.recover_queue_failure(feed, out);
                        return;
                    }
                    self.needs_fade = false;
                    let piece = Piece {
                        track: feed.track,
                        song_seq: feed.song_seq,
                        round: feed.round,
                        start: feed.next,
                        frames,
                        format: feed.format,
                    };
                    if self.ring.fill(piece).is_ok() {
                        self.is_primed = true;
                    }
                    self.feed = Some(Feed { next: feed.next + frames as u64, ..feed });
                }
                Err(cause) => {
                    self.count_failure(self.track_path(feed.track), cause);
                    self.follow((feed.round, feed.place, feed.track), fs);
                }
            }
        }
    }

    /// Rewinds decoder and resets empty output after refused queue.
    fn recover_queue_failure(&mut self, feed: Feed, out: &mut dyn Output) {
        if let Ok(at) = self.decoders.of(feed.format.codec).seek(feed.next) {
            self.feed = Some(Feed { next: at, ..feed });
        }
        if self.ring.is_empty() {
            out.clear();
            self.ring.clear();
            self.is_primed = false;
        }
    }
}

/// Playable frame near the track's end without hitting EOF.
pub(super) fn tail_frame(frames: u64, rate: u32) -> u64 {
    let margin = u64::from(rate).min(frames / 2).max(1);
    frames.saturating_sub(margin)
}

/// Clamps `start_ms` within `format`'s real length minus end margin.
pub(super) fn clamped_start_frame(format: Format, start_ms: u64) -> u64 {
    if start_ms == 0 {
        return 0;
    }
    let wanted = millis_to_frames(start_ms, format.rate);
    let margin = millis_to_frames(RESUME_END_MARGIN_MILLIS, format.rate);
    match format.frames {
        Some(total) if total > margin => wanted.min(total - margin),
        Some(_) => 0,
        None => wanted,
    }
}

/// Applies a brief linear fade-in to avoid clicks.
fn fade_in(samples: &mut [Frame], rate: u32) {
    let ramp = usize::try_from(millis_to_frames(FADE_IN_MILLIS, rate)).unwrap_or(0).min(samples.len());
    if ramp == 0 {
        return;
    }
    let total = ramp as i64;
    for (index, frame) in samples[..ramp].iter_mut().enumerate() {
        let scale = index as i64;
        frame[0] = (i64::from(frame[0]) * scale / total) as i16;
        frame[1] = (i64::from(frame[1]) * scale / total) as i16;
    }
}
