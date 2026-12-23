//! The notification LED as an install asks and work ends.

use std::time::Instant;

use server::state::Ended;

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
    /// An install asks; a pattern shows until a press.
    Asking { base: Ended, question: (usize, u32), is_lit: bool },
    /// The work ended; a batch's next job may follow.
    Settling { base: Ended, until: Instant },
    /// This pattern shows.
    Lit(Glow),
}

/// Lights the LED as work ends or asks.
#[derive(Default)]
pub struct Beacon {
    phase: Phase,
}

impl Beacon {
    /// One frame; true when the LED should change.
    pub fn follow(&mut self, app: &App, is_pressed: bool, now: Instant) -> bool {
        let was_lit = self.is_lit();
        self.step(app, is_pressed, now);
        was_lit != self.is_lit()
    }

    fn is_lit(&self) -> bool {
        self.shown().is_some()
    }

    fn shown(&self) -> Option<Glow> {
        match self.phase {
            Phase::Lit(glow) => Some(glow),
            Phase::Asking { is_lit: true, .. } => Some(Glow::Asks),
            _ => None,
        }
    }

    /// Running work, a press or touch, the setting.
    fn step(&mut self, app: &App, is_pressed: bool, now: Instant) {
        let (work, ended) = (app.state.work_count(), app.state.work_ended());
        if !app.state.settings().has_job_led {
            return self.stop(app);
        }
        if matches!(self.phase, Phase::Lit(_)) && (is_pressed || work > 0) {
            self.stop(app);
        }
        if self.follow_question(app, is_pressed) {
            return;
        }
        self.phase = match self.phase {
            Phase::Idle if work > 0 => Phase::Busy(ended),
            Phase::Busy(base) if work == 0 => Phase::Settling { base, until: now + LED_SETTLE },
            Phase::Settling { base, .. } if work > 0 => Phase::Busy(base),
            // The end was seen.
            Phase::Settling { .. } if is_pressed => Phase::Idle,
            Phase::Settling { base, until } if now >= until => Beacon::glow(app, ended.since(base)),
            phase => phase,
        };
    }

    /// Shows that an install asks; false when none does.
    fn follow_question(&mut self, app: &App, is_pressed: bool) -> bool {
        let (base, known, was_lit) = match self.phase {
            Phase::Busy(base) => (base, None, false),
            Phase::Asking { base, question, is_lit } => (base, Some(question), is_lit),
            Phase::Idle | Phase::Settling { .. } | Phase::Lit(_) => return false,
        };
        let asking = app.asking();
        // A press puts out only the question it saw.
        let is_lit = asking.is_some() && (asking != known || (was_lit && !is_pressed));
        if is_lit != was_lit {
            app.plat.want_led(&if is_lit { Pattern::of(Glow::Asks) } else { Pattern::OFF });
        }
        self.phase = asking.map_or(Phase::Busy(base), |question| Phase::Asking { base, question, is_lit });
        asking.is_some()
    }

    /// Back on screen: HOME and sleep had put it out.
    pub fn returned(&self, app: &App) {
        if let Some(glow) = self.shown() {
            app.plat.want_led(&Pattern::of(glow));
        }
    }

    /// Puts it out, as the app exits or hands over.
    pub fn stop(&mut self, app: &App) {
        if self.is_lit() {
            app.plat.want_led(&Pattern::OFF);
        }
        self.phase = Phase::Idle;
    }

    /// Shows what the ends call for; cancels alone show nothing.
    fn glow(app: &App, ended: Ended) -> Phase {
        let glow = match ended {
            Ended { failed: 1.., .. } => Glow::Failed,
            Ended { ok: 1.., .. } => Glow::Done,
            Ended { .. } => return Phase::Idle,
        };
        app.plat.want_led(&Pattern::of(glow));
        Phase::Lit(glow)
    }
}

#[cfg(test)]
mod tests;
