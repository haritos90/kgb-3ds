//! Play time per title, from the console's play history.

use std::collections::HashMap;

use crate::platform::{PlayEvent, PlayKind};
use crate::time::Y2K_UNIX_SECONDS;

/// Slots in the console's ring of play events.
pub const HISTORY_EVENTS_MAX: u32 = 73_000;
/// Events asked of the console in one call.
pub const CHUNK_EVENTS: u32 = 256;
const SECONDS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u32 = 60;

/// The console's numbers for the events counted.
const APPLICATION_LAUNCH: u8 = 0;
const APPLICATION_EXIT: u8 = 1;
const JUMP_TO_APPLICATION: u8 = 4;
const LEAVE_APPLICATION: u8 = 5;
const SHELL_CLOSE: u8 = 8;
const SHELL_OPEN: u8 = 9;
const SYSTEM_SHUTDOWN: u8 = 10;
const TIME_CHANGE_OLD: u8 = 11;
const TIME_CHANGE_NEW: u8 = 12;

impl PlayKind {
    /// From the number the console stores.
    pub fn from_code(code: u8) -> PlayKind {
        match code {
            APPLICATION_LAUNCH => PlayKind::Launch,
            APPLICATION_EXIT => PlayKind::Exit,
            JUMP_TO_APPLICATION => PlayKind::Return,
            LEAVE_APPLICATION => PlayKind::Leave,
            SHELL_CLOSE => PlayKind::LidClosed,
            SHELL_OPEN => PlayKind::LidOpened,
            SYSTEM_SHUTDOWN => PlayKind::Shutdown,
            TIME_CHANGE_OLD | TIME_CHANGE_NEW => PlayKind::ClockSet,
            _ => PlayKind::Other,
        }
    }
}

/// What the history tells of one title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Played {
    /// Minutes in spans that have a start and an end.
    pub minutes: u32,
    pub launches: u32,
    /// Minutes since 2000 of the latest start or counted end.
    pub last: Option<u32>,
    /// Minutes since 2000 of the earliest start in the history.
    pub first: Option<u32>,
    /// The latest launch's minute, and the launches in that minute.
    pub latest_launches: Option<(u32, u32)>,
}

/// Minutes since 2000 as seconds since 1970.
fn unix_seconds(minutes: u32) -> u64 {
    Y2K_UNIX_SECONDS + u64::from(minutes) * SECONDS_PER_MINUTE
}

/// Seconds since 1970 as the history's minutes since 2000.
pub fn minutes_of(seconds: u64) -> u32 {
    let minutes = seconds.saturating_sub(Y2K_UNIX_SECONDS) / SECONDS_PER_MINUTE;
    u32::try_from(minutes).unwrap_or(u32::MAX)
}

impl Played {
    /// Its launches in `minute`, when that is its latest launch's.
    pub fn launches_in(&self, minute: u32) -> u32 {
        self.latest_launches.filter(|(at, _)| *at == minute).map_or(0, |(_, count)| count)
    }

    /// Whole hours, and the minutes left over.
    pub fn hours_and_minutes(&self) -> (u32, u32) {
        (self.minutes / MINUTES_PER_HOUR, self.minutes % MINUTES_PER_HOUR)
    }

    /// The last play in seconds since 1970.
    pub fn last_seconds(&self) -> Option<u64> {
        self.last.map(unix_seconds)
    }

    /// The first play in seconds since 1970.
    pub fn first_seconds(&self) -> Option<u64> {
        self.first.map(unix_seconds)
    }
}

/// A span being counted.
#[derive(Clone, Copy, Debug)]
struct Open {
    title: u64,
    /// When counting began, or resumed with the lid.
    since: u32,
    /// Minutes counted before the lid closed.
    banked: u32,
    is_paused: bool,
}

/// Play time per title, fed oldest event first.
#[derive(Debug, Default)]
pub struct Tally {
    played: HashMap<u64, Played>,
    open: Option<Open>,
}

impl Tally {
    pub fn add(&mut self, event: PlayEvent) {
        let PlayEvent { title, kind, minutes } = event;
        match kind {
            PlayKind::Launch => {
                let played = self.played.entry(title).or_default();
                played.launches = played.launches.saturating_add(1);
                let before = played.launches_in(minutes);
                played.latest_launches = Some((minutes, before.saturating_add(1)));
                self.start(title, minutes);
            }
            PlayKind::Return => self.start(title, minutes),
            PlayKind::Exit | PlayKind::Leave => self.stop(title, minutes),
            PlayKind::LidClosed => self.pause(minutes),
            PlayKind::LidOpened => self.resume(minutes),
            PlayKind::Shutdown | PlayKind::ClockSet => self.open = None,
            PlayKind::Other => {}
        }
    }

    /// What each title played; a span still open is dropped.
    pub fn finish(self) -> HashMap<u64, Played> {
        self.played
    }

    /// Replaces a span still open.
    fn start(&mut self, title: u64, minutes: u32) {
        self.open = Some(Open { title, since: minutes, banked: 0, is_paused: false });
        let played = self.played.entry(title).or_default();
        played.first = Some(played.first.map_or(minutes, |first| first.min(minutes)));
        self.mark(title, minutes);
    }

    /// Counts `title`'s open span; another end is ignored.
    fn stop(&mut self, title: u64, minutes: u32) {
        let Some(open) = self.open.filter(|open| open.title == title) else { return };
        self.open = None;
        // A clock that went back leaves the span uncounted.
        let running = if open.is_paused { Some(0) } else { minutes.checked_sub(open.since) };
        let Some(running) = running else { return };
        let played = self.played.entry(title).or_default();
        played.minutes = played.minutes.saturating_add(open.banked.saturating_add(running));
        self.mark(title, minutes);
    }

    /// The lid closed: what ran so far is banked.
    fn pause(&mut self, minutes: u32) {
        let Some(open) = self.open.as_mut().filter(|open| !open.is_paused) else { return };
        match minutes.checked_sub(open.since) {
            Some(running) => {
                open.banked = open.banked.saturating_add(running);
                open.is_paused = true;
            }
            None => self.open = None,
        }
    }

    fn resume(&mut self, minutes: u32) {
        if let Some(open) = self.open.as_mut().filter(|open| open.is_paused) {
            open.since = minutes;
            open.is_paused = false;
        }
    }

    fn mark(&mut self, title: u64, minutes: u32) {
        let played = self.played.entry(title).or_default();
        played.last = Some(played.last.map_or(minutes, |last| last.max(minutes)));
    }
}

/// The run of the ring one call reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// The slot of its first event.
    pub at: u32,
    pub count: u32,
}

impl Chunk {
    /// The slot after its last event.
    pub fn end(self) -> u32 {
        (self.at + self.count) % HISTORY_EVENTS_MAX
    }

    /// Events written, by the end slot the console reported.
    pub fn read(self, end: i32) -> u32 {
        // The end slot may come wrapped or unwrapped.
        let Some(end) = u32::try_from(end).ok().filter(|end| *end <= HISTORY_EVENTS_MAX) else { return 0 };
        let read = (end + HISTORY_EVENTS_MAX - self.at) % HISTORY_EVENTS_MAX;
        if read <= self.count { read } else { 0 }
    }
}

/// The calls reading `length` events from slot `start`, oldest first.
pub fn chunks(start: i32, length: i32) -> impl Iterator<Item = Chunk> {
    let slot = u32::try_from(start).ok().filter(|start| *start < HISTORY_EVENTS_MAX);
    let length = u32::try_from(length).ok().filter(|length| *length <= HISTORY_EVENTS_MAX);
    let (mut at, mut left) = slot.zip(length).unwrap_or_default();
    std::iter::from_fn(move || {
        // Each call stops at the ring's end.
        let count = left.min(CHUNK_EVENTS).min(HISTORY_EVENTS_MAX - at);
        (count > 0).then(|| {
            let chunk = Chunk { at, count };
            (at, left) = (chunk.end(), left - count);
            chunk
        })
    })
}

#[cfg(test)]
mod tests;
