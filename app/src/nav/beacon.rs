//! The notification LED once the last job ends.

use std::time::Instant;

use server::state::{Ended, Note};

use crate::app::App;
use crate::period::LED_SETTLE;
use crate::platform::{Glow, Pattern};

/// Where the beacon is.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Phase {
    /// No work seen.
    #[default]
    Idle,
    /// Work runs; the ends counted when it began.
    Busy(Ended),
    /// The work ended; a batch's next job may follow.
    Settling { base: Ended, until: Instant },
    /// A pattern shows.
    Lit,
}

/// Lights the LED when work ends, until a press.
#[derive(Default)]
pub struct Beacon {
    phase: Phase,
    /// A failed call is logged once, and lights nothing after.
    has_failed: bool,
}

impl Beacon {
    /// One frame: running work, a press or touch, the setting.
    pub fn follow(&mut self, app: &App, is_pressed: bool, now: Instant) {
        let (work, ended) = (app.state.work_count(), app.state.work_ended());
        if !app.state.settings().has_job_led {
            return self.stop(app);
        }
        if self.phase == Phase::Lit && (is_pressed || work > 0) {
            self.stop(app);
        }
        self.phase = match self.phase {
            Phase::Idle if work > 0 => Phase::Busy(ended),
            Phase::Busy(base) if work == 0 => Phase::Settling { base, until: now + LED_SETTLE },
            Phase::Settling { base, .. } if work > 0 => Phase::Busy(base),
            // The end was seen.
            Phase::Settling { .. } if is_pressed => Phase::Idle,
            Phase::Settling { base, until } if now >= until => self.glow(app, ended.since(base)),
            phase => phase,
        };
    }

    /// Puts it out, as the app exits or hands over.
    pub fn stop(&mut self, app: &App) {
        if self.phase == Phase::Lit {
            self.send(app, &Pattern::OFF);
        }
        self.phase = Phase::Idle;
    }

    /// Shows what the ends call for; cancels alone show nothing.
    fn glow(&mut self, app: &App, ended: Ended) -> Phase {
        let glow = match ended {
            Ended { failed: 1.., .. } => Glow::Failed,
            Ended { ok: 1.., .. } => Glow::Done,
            Ended { .. } => return Phase::Idle,
        };
        if !self.has_failed && self.send(app, &Pattern::of(glow)) { Phase::Lit } else { Phase::Idle }
    }

    /// Sends `pattern`; the first failure is logged.
    fn send(&mut self, app: &App, pattern: &Pattern) -> bool {
        let Err(cause) = app.plat.set_led(pattern) else { return true };
        if !std::mem::replace(&mut self.has_failed, true) {
            app.state.log(Note::led_failed(&cause));
        }
        false
    }
}

#[cfg(test)]
mod tests;
