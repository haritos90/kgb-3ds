//! Jumps followed through the play history, oldest event first.

use super::Jump;
use crate::platform::{PlayEvent, PlayKind};
use crate::titles::play_time::Tally;

/// Not started this many minutes after, it never started.
const LATE_MINUTES: u32 = 5;

/// What the history tells of one jump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Its start may still come: kept.
    Waiting,
    /// Never started, or no longer in the history.
    Dropped,
    /// Started at `at`, then played `minutes` in spans that ended.
    Started { at: u32, minutes: u32 },
}

/// Where one jump stands in the events read so far.
#[derive(Debug)]
enum Stage {
    Waiting,
    /// The core runs since `at`; `tally` counts its spans.
    Running {
        at: u32,
        tally: Tally,
    },
    Ended {
        at: u32,
        minutes: u32,
    },
}

#[derive(Debug)]
struct Watch {
    jump: Jump,
    stage: Stage,
    /// Its core's launches in the jump's minute read so far.
    launches: u32,
}

/// The minutes of `core`'s spans that ended.
fn ended(tally: Tally, core: u64) -> u32 {
    tally.finish().get(&core).map_or(0, |played| played.minutes)
}

impl Watch {
    /// Whether `event` is the jump's core starting.
    fn is_started_by(&self, event: &PlayEvent) -> bool {
        // In its own minute, only a launch after the note.
        let is_after = event.minutes != self.jump.at || self.jump.launches.is_none_or(|noted| self.launches > noted);
        matches!(self.stage, Stage::Waiting)
            && event.kind == PlayKind::Launch
            && event.title == self.jump.core
            && window(&self.jump).contains(&event.minutes)
            && is_after
    }

    /// Counts a running core until it exits or another starts.
    fn follow(&mut self, event: PlayEvent) {
        let Stage::Running { at, tally } = &mut self.stage else { return };
        let is_own = event.title == self.jump.core;
        match event.kind {
            PlayKind::Exit if is_own => tally.add(event),
            // Its open span is lost; ended spans stay counted.
            PlayKind::Launch | PlayKind::Shutdown | PlayKind::ClockSet => {}
            PlayKind::Return if !is_own => {}
            _ => {
                tally.add(event);
                return;
            }
        }
        let minutes = ended(std::mem::take(tally), self.jump.core);
        self.stage = Stage::Ended { at: *at, minutes };
    }
}

/// The open jumps, oldest first, fed the history in order.
#[derive(Debug)]
pub struct Closer {
    watches: Vec<Watch>,
}

impl Closer {
    pub fn new(jumps: &[Jump]) -> Closer {
        let watch = |jump: &Jump| Watch { jump: jump.clone(), stage: Stage::Waiting, launches: 0 };
        Closer { watches: jumps.iter().map(watch).collect() }
    }

    pub fn add(&mut self, event: PlayEvent) {
        // A run ends before a launch starts another.
        for watch in &mut self.watches {
            watch.follow(event);
            let is_launch = event.kind == PlayKind::Launch && event.title == watch.jump.core;
            let is_counted = is_launch && event.minutes == watch.jump.at;
            watch.launches = watch.launches.saturating_add(u32::from(is_counted));
        }
        // An older jump still waiting never started.
        if let Some(watch) = self.watches.iter_mut().rev().find(|watch| watch.is_started_by(&event)) {
            let mut tally = Tally::default();
            tally.add(event);
            watch.stage = Stage::Running { at: event.minutes, tally };
        }
    }

    /// Each jump's outcome once the whole history was read.
    pub fn finish(self, now: u32) -> Vec<(Jump, Outcome)> {
        let outcome = |watch: Watch| {
            let outcome = match watch.stage {
                // Its end is missing: the launch still counts.
                Stage::Running { at, tally } => Outcome::Started { at, minutes: ended(tally, watch.jump.core) },
                Stage::Ended { at, minutes } => Outcome::Started { at, minutes },
                Stage::Waiting if window(&watch.jump).contains(&now) => Outcome::Waiting,
                // Past its window, or the clock set back before it.
                Stage::Waiting => Outcome::Dropped,
            };
            (watch.jump, outcome)
        };
        self.watches.into_iter().map(outcome).collect()
    }
}

/// The minutes its core may start in, from the jump's.
fn window(jump: &Jump) -> std::ops::Range<u32> {
    jump.at..jump.at.saturating_add(LATE_MINUTES)
}
