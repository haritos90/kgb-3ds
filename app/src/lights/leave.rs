//! Leaving: launch, reboot or power-off; a jump awaits the lid.

use std::time::Instant;

use server::platform::Power;
use server::state::{Note, State};
use ui::fade::Fade;

use super::{Lights, Shell};
use crate::period::{EXIT_FADE_FRAMES, LEAVE_PAUSE, RESTART_SETTLE, UPDATE_RESTART_PAUSE};

/// A requested launch, reboot or power-off, and when to close.
pub(super) struct Leaving {
    action: Power,
    at: Instant,
    /// Waits for an open lid, settled screens, text and writing.
    is_held: bool,
    /// Whether the log said a due leave waits for work.
    is_wait_logged: bool,
    /// Since when a held leave saw lit screens.
    lit_since: Option<Instant>,
    /// Whether new work is refused already.
    is_closing: bool,
}

/// Nothing new starts while the app closes.
fn close_for_action(state: &State) {
    state.begin_closing();
    state.log(Note::closing_for_action());
}

/// Keeps serving while `action` waits for the lid; says so.
fn wait_for_lid(state: &State, action: &Power) {
    state.reopen();
    state.log(if *action == Power::Restart { Note::restart_waits_for_lid() } else { Note::launch_waits_for_lid() });
}

/// Whether `action`, asked by an install, would lose unsaved text.
fn waits_for_text(shell: &impl Shell, action: &Power) -> bool {
    *action == Power::Restart && shell.holds_text()
}

impl Lights {
    /// The launch, reboot or power-off the app closes for.
    #[cfg(test)]
    pub fn leaving(&self) -> Option<Power> {
        self.leaving.as_ref().filter(|leaving| leaving.is_closing).map(|leaving| leaving.action.clone())
    }

    /// What the app closes for; drops any waiting request.
    pub fn finish_leaving(&mut self, shell: &mut impl Shell) -> Option<Power> {
        let leaving = self.leaving.take()?;
        if leaving.is_closing {
            Some(leaving.action)
        } else {
            shell.drop_power(&leaving.action);
            None
        }
    }

    /// How lit screens fade on an exit; jumps do not.
    pub fn exit_fade(&self, is_shown: bool) -> Option<Fade> {
        (is_shown && self.is_lit() && self.leaving.is_none()).then(|| Fade::new(EXIT_FADE_FRAMES))
    }

    /// Notes a power request; newer ones replace a waiting one.
    pub(super) fn heed_power_request(
        &mut self,
        shell: &mut impl Shell,
        state: &State,
        now: Instant,
        take: impl FnOnce() -> Option<Power>,
    ) {
        if self.leaving.as_ref().is_some_and(|leaving| leaving.is_closing) {
            return;
        }
        let Some(action) = take() else { return };
        // The update runs at the next start instead.
        if action == Power::Restart && self.leaving.is_some() {
            return;
        }
        // A jump under a closed lid keeps serving meanwhile.
        let is_seen = !action.is_jump() || self.is_lid_open(shell, now);
        // Saving the text is work, so none is refused yet.
        let is_closing = is_seen && !waits_for_text(shell, &action);
        if is_closing {
            close_for_action(state);
        } else if !is_seen {
            wait_for_lid(state, &action);
        }
        // An update shows that it is restarting for a moment.
        let pause = if action == Power::Restart { UPDATE_RESTART_PAUSE } else { LEAVE_PAUSE };
        let (is_held, lit_since) = (action == Power::Restart || !is_closing, self.is_lit().then_some(now));
        let next = Leaving { action, at: now + pause, is_held, is_wait_logged: false, lit_since, is_closing };
        if let Some(old) = self.leaving.replace(next) {
            shell.drop_power(&old.action);
        }
    }

    /// Whether the app closes now; a held leave may wait.
    pub(super) fn is_due_to_leave(&mut self, shell: &mut impl Shell, state: &State, now: Instant) -> bool {
        let due = self.leaving.as_ref().filter(|leaving| now >= leaving.at).map(|leaving| leaving.action.clone());
        if due.as_ref().is_some_and(|action| self.may_leave(shell, state, action, now)) {
            return true;
        }
        self.log_work_wait(state);
        false
    }

    /// Held leaves wait for lit, settled screens, text and writing.
    fn may_leave(&mut self, shell: &mut impl Shell, state: &State, action: &Power, now: Instant) -> bool {
        let is_lid_open = self.is_lid_open(shell, now);
        let Some(leaving) = &mut self.leaving else { return true };
        // Closed since the ask: held as if asked under it.
        if action.is_jump() && !is_lid_open && !leaving.is_held {
            (leaving.is_held, leaving.is_closing) = (true, false);
            wait_for_lid(state, action);
        }
        if !leaving.is_held {
            return true;
        }
        let is_free = is_lid_open && !state.is_writing() && !waits_for_text(shell, action);
        // Screens dark by choice come on by the usual path.
        if is_free && self.is_dark && !self.is_lid_dark {
            self.light(shell, state, true);
        }
        let is_ready = is_free && self.is_lit();
        let Some(leaving) = &mut self.leaving else { return true };
        if !is_ready {
            leaving.lit_since = None;
            return false;
        }
        let since = *leaving.lit_since.get_or_insert(now);
        // Only now is new work refused: the wait is over.
        if !std::mem::replace(&mut leaving.is_closing, true) {
            close_for_action(state);
        }
        now.saturating_duration_since(since) >= RESTART_SETTLE
    }

    /// Says once that a held leave waits for writing jobs.
    fn log_work_wait(&mut self, state: &State) {
        let is_writing = state.is_writing();
        if let Some(leaving) = &mut self.leaving
            && leaving.is_held
            && is_writing
            && !leaving.is_wait_logged
        {
            leaving.is_wait_logged = true;
            let is_restart = leaving.action == Power::Restart;
            state.log(if is_restart { Note::restart_waits_for_work() } else { Note::launch_waits_for_work() });
        }
    }
}
