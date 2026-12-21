//! The songs of a folder in the order they play.

use std::collections::VecDeque;
use std::sync::Arc;

pub use crate::config::Repeat;
use crate::paths;

/// A song as the list read it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Track {
    pub path: String,
    /// The tag's title, else the file's name.
    pub title: String,
    /// Artist and album, joined; empty without tags.
    pub detail: String,
    /// Milliseconds, when read.
    pub millis: Option<u64>,
}

/// The order songs play in, and where it stands.
#[derive(Clone, Debug)]
pub struct Queue {
    tracks: Arc<[Track]>,
    /// Indexes into `tracks`, in play order.
    order: Vec<usize>,
    /// Future shuffled rounds awaiting playback.
    staged: VecDeque<Vec<usize>>,
    /// Round number of the active order.
    round: u64,
    at: usize,
    shuffle: bool,
    repeat: Repeat,
    seed: u64,
}

impl Queue {
    /// `tracks` from `first` on; `seed` shuffles.
    pub fn new(tracks: Arc<[Track]>, first: usize, seed: u64) -> Queue {
        let order = (0..tracks.len()).collect();
        let at = first.min(tracks.len().saturating_sub(1));
        Queue {
            tracks,
            order,
            staged: VecDeque::new(),
            round: 0,
            at,
            shuffle: false,
            repeat: Repeat::Off,
            seed: seed | 1,
        }
    }

    pub fn tracks(&self) -> &Arc<[Track]> {
        &self.tracks
    }

    /// Remaps matching track paths from `from` to `to`.
    pub fn remap_prefix(&mut self, from: &str, to: &str) -> usize {
        if !self.tracks.iter().any(|track| paths::remap_prefix(&track.path, from, to).is_some()) {
            return 0;
        }
        let mut changed = 0usize;
        let updated: Vec<Track> = self
            .tracks
            .iter()
            .map(|track| match paths::remap_prefix(&track.path, from, to) {
                Some(path) => {
                    changed += 1;
                    Track { path, ..track.clone() }
                }
                None => track.clone(),
            })
            .collect();
        self.tracks = updated.into();
        changed
    }

    /// The song now, as an index into `tracks`.
    pub fn now(&self) -> Option<usize> {
        self.order.get(self.at).copied()
    }

    /// Its place in play order, from zero, and the count.
    pub fn place(&self) -> (usize, usize) {
        (self.at, self.order.len())
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn round(&self) -> u64 {
        self.round
    }

    /// Drops any pre-staged future shuffled rounds.
    pub fn clear_staged(&mut self) {
        self.staged.clear();
    }

    /// Play order for `round`, active or staged.
    pub fn order_for(&self, round: u64) -> Option<&[usize]> {
        if round == self.round {
            Some(&self.order)
        } else {
            let offset = usize::try_from(round.checked_sub(self.round + 1)?).ok()?;
            self.staged.get(offset).map(Vec::as_slice)
        }
    }

    /// Commits staged rounds up to `target` into active order.
    pub fn commit_round(&mut self, target: u64) {
        while self.round < target {
            let Some(next) = self.staged.pop_front() else { break };
            self.order = next;
            self.round += 1;
        }
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        if self.repeat != repeat {
            self.repeat = repeat;
            self.staged.clear();
        }
    }

    /// The play slot holding `track`, if present.
    pub fn slot_of(&self, track: usize) -> Option<usize> {
        self.order.iter().position(|&item| item == track)
    }

    /// Moves to the slot holding `track`, returning that slot.
    pub fn go_track(&mut self, track: usize) -> Option<usize> {
        let place = self.slot_of(track)?;
        self.at = place;
        Some(place)
    }

    /// The place after `place` when a song ends by itself.
    pub fn after(&self, place: usize) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        match self.repeat {
            Repeat::Song => Some(place),
            Repeat::Folder => Some((place + 1) % self.order.len()),
            Repeat::Off => (place + 1 < self.order.len()).then_some(place + 1),
        }
    }

    /// Next place, committing or reshuffling on folder wrap.
    pub fn advance(&mut self, place: usize, last_track: usize) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        match self.repeat {
            Repeat::Song => Some(place),
            Repeat::Folder if place + 1 < self.order.len() => Some(place + 1),
            Repeat::Folder => {
                if self.shuffle && self.order.len() > 1 {
                    if let Some(next) = self.staged.pop_front() {
                        self.order = next;
                        self.round += 1;
                        self.staged.clear();
                    } else {
                        self.reshuffle_wrap(last_track);
                    }
                } else {
                    self.staged.clear();
                }
                Some(0)
            }
            Repeat::Off => (place + 1 < self.order.len()).then_some(place + 1),
        }
    }

    /// Next round and place, staging reshuffles for buffered tracks.
    pub fn advance_staged(&mut self, round: u64, place: usize, last_track: usize) -> Option<(u64, usize)> {
        let len = self.order.len();
        if len == 0 {
            return None;
        }
        match self.repeat {
            Repeat::Song => Some((round, place)),
            Repeat::Folder if place + 1 < len => Some((round, place + 1)),
            Repeat::Folder => {
                if !self.shuffle || len <= 1 {
                    return Some((round, 0));
                }
                let next_round = round + 1;
                if self.order_for(next_round).is_none() {
                    let next_order = self.shuffled_wrap(last_track);
                    self.staged.push_back(next_order);
                }
                Some((next_round, 0))
            }
            Repeat::Off => (place + 1 < len).then_some((round, place + 1)),
        }
    }

    /// Moves to `place` in play order.
    pub fn go(&mut self, place: usize) {
        self.at = place.min(self.order.len().saturating_sub(1));
    }

    /// The place Next goes to: on, even under Repeat song.
    pub fn skip(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        match self.repeat {
            Repeat::Off => (self.at + 1 < self.order.len()).then_some(self.at + 1),
            Repeat::Folder | Repeat::Song => Some((self.at + 1) % self.order.len()),
        }
    }

    /// Manual skip place, committing or reshuffling on folder wrap.
    pub fn advance_skip(&mut self) -> Option<usize> {
        let next = self.skip()?;
        if next == 0 && self.repeat == Repeat::Folder && self.shuffle && self.order.len() > 1 {
            if let Some(staged) = self.staged.pop_front() {
                self.order = staged;
                self.round += 1;
                self.staged.clear();
            } else if let Some(last_track) = self.now() {
                self.reshuffle_wrap(last_track);
            }
        } else {
            self.staged.clear();
        }
        Some(next)
    }

    /// The place Previous goes to; the first stays first.
    pub fn back(&self) -> usize {
        match (self.at, self.repeat) {
            (0, Repeat::Folder | Repeat::Song) => self.order.len().saturating_sub(1),
            (at, _) => at.saturating_sub(1),
        }
    }

    /// The track index at play place `place`.
    pub fn track_at(&self, place: usize) -> Option<usize> {
        self.order.get(place).copied()
    }

    /// The songs that play next when this one ends.
    pub fn upcoming(&self) -> impl Iterator<Item = usize> + '_ {
        let len = self.order.len();
        let is_song = self.repeat == Repeat::Song;
        let wraps = self.repeat == Repeat::Folder;
        let staged = wraps.then(|| self.staged.front()).flatten();
        let range = if is_song { self.at..self.at + usize::from(self.at < len) } else { self.at + 1..self.at + len };
        range.filter(move |place| is_song || wraps || *place < len).filter_map(move |place| {
            if place < len {
                self.order.get(place).copied()
            } else {
                staged.unwrap_or(&self.order).get(place - len).copied()
            }
        })
    }

    /// On puts now first and shuffles all other tracks.
    pub fn set_shuffle(&mut self, on: bool) {
        self.shuffle = on;
        self.staged.clear();
        let Some(now) = self.now() else { return };
        if on {
            let mut order = std::mem::take(&mut self.order);
            order.clear();
            order.push(now);
            order.extend((0..self.tracks.len()).filter(|&track| track != now));
            self.at = 0;
            self.shuffle_slice(&mut order, 1);
            self.order = order;
        } else {
            self.order.clear();
            self.order.extend(0..self.tracks.len());
            self.at = now;
        }
    }

    /// Reshuffles for a new round, avoiding `last_track` first.
    pub fn reshuffle_wrap(&mut self, last_track: usize) {
        self.staged.clear();
        if !self.shuffle || self.order.len() <= 1 {
            return;
        }
        self.order = self.shuffled_wrap(last_track);
        self.round += 1;
    }

    /// Builds a shuffled next round avoiding `last_track` first.
    fn shuffled_wrap(&mut self, last_track: usize) -> Vec<usize> {
        let mut next: Vec<usize> = (0..self.tracks.len()).collect();
        self.shuffle_slice(&mut next, 0);
        if next.len() > 1 && next[0] == last_track {
            let pick = 1 + (self.next_rand() as usize % (next.len() - 1));
            next.swap(0, pick);
        }
        next
    }

    fn shuffle_slice(&mut self, items: &mut [usize], start: usize) {
        let len = items.len();
        if len <= start + 1 {
            return;
        }
        for index in (start + 1..len).rev() {
            let span = (index - start + 1) as u64;
            let other = start + (self.next_rand() % span) as usize;
            items.swap(index, other);
        }
    }

    fn next_rand(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }
}

#[cfg(test)]
mod tests;
