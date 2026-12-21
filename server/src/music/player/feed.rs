//! Decoding, buffering, seeking and queue reordering for `Player`.

use std::io;

use super::super::queue::{Queue, Repeat};
use super::super::ring::{BLOCK_FRAMES, Piece};
use super::super::{Format, Frame, Kind, millis_to_frames, unsupported};
use super::{Event, FADE_IN_MILLIS, Feed, Heard, Output, Player, RESUME_END_MARGIN_MILLIS, Status, Step};
use crate::platform::Fs;

impl Player {
    /// Plays from place `place`, keeping the status.
    pub(super) fn start_at(&mut self, place: usize, direction: Step, fs: &dyn Fs, out: &mut dyn Output) {
        if let Some(queue) = self.queue.as_mut() {
            queue.go(place);
        }
        self.start(0, direction, fs, out);
    }

    /// Clears the output and decodes the queue's song from `frame`.
    pub(super) fn start(&mut self, frame: u64, direction: Step, fs: &dyn Fs, out: &mut dyn Output) {
        self.start_seeking(direction, fs, out, |_| frame);
    }

    /// Clears output and starts `first` at `start_ms` when opened.
    pub(super) fn start_play(&mut self, first: usize, start_ms: u64, fs: &dyn Fs, out: &mut dyn Output) {
        self.start_seeking(Step::Forward, fs, out, |feed| {
            if feed.track == first { clamped_start_frame(feed.format, start_ms) } else { 0 }
        });
    }

    fn start_seeking(
        &mut self,
        direction: Step,
        fs: &dyn Fs,
        out: &mut dyn Output,
        target_of: impl FnOnce(Feed) -> u64,
    ) {
        self.drop_sound(out);
        if let Some(queue) = self.queue.as_mut() {
            queue.clear_staged();
        }
        let Some((round, place)) = self.queue.as_ref().map(|queue| (queue.round(), queue.place().0)) else { return };
        self.feed = self.open_from(round, place, direction, fs);
        let Some(feed) = self.feed.as_mut() else { return self.stop(out) };
        let frame = target_of(*feed);
        if frame > 0 {
            let codec = feed.format.codec;
            feed.next =
                self.decoders.of(codec).seek(frame).unwrap_or_else(|_| self.decoders.of(codec).seek(0).unwrap_or(0));
        }
        let feed = *feed;
        if let Some(queue) = self.queue.as_mut() {
            queue.go(feed.place);
        }
        self.heard = Some(Heard {
            track: feed.track,
            song_seq: feed.song_seq,
            round: feed.round,
            frame: feed.next,
            format: feed.format,
        });
        self.needs_fade = true;
    }

    /// Opens the song at `place`, walking `direction` past failures.
    pub(super) fn open_from(&mut self, round: u64, mut place: usize, direction: Step, fs: &dyn Fs) -> Option<Feed> {
        let queue = self.queue.as_ref()?;
        let tracks = queue.tracks().clone();
        let wraps = queue.repeat() != Repeat::Off;
        let order: Vec<usize> = queue.order_for(round)?.to_vec();
        let count = order.len();
        for _ in 0..count {
            let track_index = *order.get(place)?;
            let track = &tracks[track_index];
            match self.open(&track.path, fs) {
                Ok(format) => {
                    self.open_track = Some(track_index);
                    let song_seq = self.alloc_seq();
                    return Some(Feed { track: track_index, song_seq, round, place, format, next: 0 });
                }
                Err(cause) => self.events.push(Event::Failed { path: track.path.clone(), cause }),
            }
            place = match direction {
                Step::Forward if place + 1 < count => place + 1,
                Step::Forward if wraps => 0,
                Step::Backward if place > 0 => place - 1,
                Step::Backward if wraps => count.saturating_sub(1),
                _ => return None,
            };
        }
        None
    }

    fn open(&mut self, path: &str, fs: &dyn Fs) -> io::Result<Format> {
        self.decoders.close_all();
        self.open_track = None;
        let Kind::Plays(codec) = Kind::of(path) else { return Err(unsupported()) };
        let file = fs.open(path)?;
        self.decoders.of(codec).open(file)
    }

    /// Changes queue order and flushes mismatched pre-buffered tracks.
    pub(super) fn reorder(&mut self, fs: &dyn Fs, out: &mut dyn Output, change: impl FnOnce(&mut Queue)) {
        let heard = self.heard_now(out);
        let Some(queue) = self.queue.as_mut() else { return };
        if let Some(heard) = heard {
            queue.go_track(heard.track);
        }
        change(queue);
        let Some(heard) = heard else { return };
        let Some(new_place) = queue.go_track(heard.track) else { return };
        let current_round = queue.round();
        let next_slot = queue.after(new_place);
        let expected_next = next_slot.and_then(|slot| queue.track_at(slot));
        let (future, mismatch) = self.future_buffered(heard.song_seq, current_round);
        if let Some((_, next_track)) = future {
            if mismatch || expected_next != Some(next_track) || self.feed.is_none() {
                self.start(heard.frame, Step::Forward, fs, out);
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
            self.feed = self.next_feed_from(current_round, new_place, heard.track, fs);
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

    /// Seeks within the heard track and clears staged rounds.
    fn seek_in_track(&mut self, heard: Heard, place: Option<usize>, frame: u64, fs: &dyn Fs, out: &mut dyn Output) {
        if let Some(queue) = self.queue.as_mut() {
            queue.clear_staged();
        }
        if self.open_track == Some(heard.track) {
            self.drop_sound(out);
            let codec = heard.format.codec;
            if let Ok(at) = self.decoders.of(codec).seek(frame) {
                let slot = place.unwrap_or(0);
                self.feed = Some(Feed {
                    track: heard.track,
                    song_seq: heard.song_seq,
                    round: heard.round,
                    place: slot,
                    format: heard.format,
                    next: at,
                });
                self.heard = Some(Heard { frame: at, ..heard });
                self.needs_fade = true;
                return;
            }
        }
        self.start(frame, Step::Forward, fs, out);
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

    /// Hands played blocks back and fills the free ones.
    pub fn step(&mut self, fs: &dyn Fs, out: &mut dyn Output) {
        self.drain_played(out);
        if self.status != Status::Playing {
            return;
        }
        if let Some(feed) = self.feed.filter(|_| self.is_primed && self.ring.is_empty()) {
            self.ring.starved();
            self.events.push(Event::Starved { path: self.track_path(feed.track) });
        }
        self.fill(fs, out);
        self.sync_playing();
        if self.feed.is_none() && self.ring.is_empty() {
            self.stop(out);
        }
    }

    fn fill(&mut self, fs: &dyn Fs, out: &mut dyn Output) {
        // Songs that end at once, so the loop ends.
        let mut empty = 0;
        while let (Some(block), Some(feed)) = (self.ring.free(), self.feed) {
            if empty > self.queue.as_ref().map_or(0, |queue| queue.place().1) {
                self.feed = None;
                return;
            }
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
                    empty += 1;
                    self.feed = self.next_feed_from(feed.round, feed.place, feed.track, fs);
                }
                Ok(frames) => {
                    empty = 0;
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
                    empty += 1;
                    let path = self.track_path(feed.track);
                    self.events.push(Event::Failed { path, cause });
                    self.feed = self.next_feed_from(feed.round, feed.place, feed.track, fs);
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

    /// The song that follows `place` by itself, opened.
    fn next_feed_from(&mut self, round: u64, place: usize, last_track: usize, fs: &dyn Fs) -> Option<Feed> {
        let (next_round, next_place) = self.queue.as_mut()?.advance_staged(round, place, last_track)?;
        self.open_from(next_round, next_place, Step::Forward, fs)
    }
}

/// Playable frame near the track's end without hitting EOF.
pub(super) fn tail_frame(frames: u64, rate: u32) -> u64 {
    let margin = u64::from(rate).min(frames / 2).max(1);
    frames.saturating_sub(margin)
}

/// Clamps `start_ms` within `format`'s real length minus end margin.
fn clamped_start_frame(format: Format, start_ms: u64) -> u64 {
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
