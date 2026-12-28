//! Leaving: launch, reboot or power-off; a jump awaits the lid.

use std::time::Instant;

use server::platform::Power;
use server::state::{Note, State};
use server::title_id;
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

impl Leaving {
    /// Whether work holds it; once closing, waiting work does not.
    fn waits_for_work(&self, state: &State) -> bool {
        if self.is_closing { state.is_writing_past_queue() } else { state.is_writing_or_queued() }
    }

    /// Refuses new work; false when some began just before.
    fn close(&mut self, state: &State) -> bool {
        if self.is_closing {
            return true;
        }
        if !state.begin_closing() {
            return false;
        }
        if state.is_writing_or_queued() {
            state.reopen();
            return false;
        }
        state.log(Note::closing_for_action());
        self.is_closing = true;
        true
    }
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

impl Lights {
    /// The launch, reboot or power-off the app closes for.
    #[cfg(test)]
    pub fn leaving(&self) -> Option<Power> {
        self.leaving.as_ref().filter(|leaving| leaving.is_closing).map(|leaving| leaving.action.clone())
    }

    /// Whether a launch, reboot or power off waits.
    pub fn has_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    /// What the app closes for; else drops the request.
    pub fn finish_leaving(&mut self, shell: &mut impl Shell) -> Option<Power> {
        let leaving = self.leaving.take()?;
        // A removal under way may have ended since.
        if leaving.is_closing && !matches!(shell.check_power(&leaving.action), Some(Err(_))) {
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
        // Nobody confirmed it here: text and work come first.
        let is_held = !is_seen || action == Power::Restart;
        if !is_held {
            close_for_action(state);
        } else if !is_seen {
            wait_for_lid(state, &action);
        }
        // An update shows that it is restarting for a moment.
        let pause = if action == Power::Restart { UPDATE_RESTART_PAUSE } else { LEAVE_PAUSE };
        let lit_since = self.is_lit().then_some(now);
        let next = Leaving { action, at: now + pause, is_held, is_wait_logged: false, lit_since, is_closing: !is_held };
        if let Some(old) = self.leaving.replace(next) {
            shell.drop_power(&old.action);
        }
    }

    /// Whether the app closes now; a held leave may wait.
    pub(super) fn is_due_to_leave(&mut self, shell: &mut impl Shell, state: &State, now: Instant) -> bool {
        let Some(leaving) = &self.leaving else { return false };
        let (is_due, action) = (now >= leaving.at, leaving.action.clone());
        // A held one closes early, once it can.
        let may_leave = (is_due || leaving.is_held) && self.may_leave(shell, state, &action, now);
        if may_leave && is_due {
            return self.finds_title(shell, state, &action);
        }
        self.log_work_wait(state);
        false
    }

    /// Whether `action`'s title is there; gone, the app stays.
    fn finds_title(&mut self, shell: &mut impl Shell, state: &State, action: &Power) -> bool {
        let Some(found) = shell.check_power(action) else { return false };
        let Err(why) = found else { return true };
        self.leaving = None;
        state.reopen();
        shell.drop_power(action);
        shell.say_not_started(why);
        if let Power::Launch(id, _) | Power::LaunchWith(id, ..) = action {
            state.log(Note::homebrew_launch_failed(&title_id::hex(*id).to_string(), why));
        }
        false
    }

    /// Held leaves wait for lit, settled screens, text and writing.
    fn may_leave(&mut self, shell: &mut impl Shell, state: &State, action: &Power, now: Instant) -> bool {
        let is_lid_open = self.is_lid_open(shell, now);
        let Some(leaving) = &mut self.leaving else { return true };
        // Closed since the ask: held as if asked under it.
        if leaving.is_closing && action.is_jump() && !is_lid_open {
            (leaving.is_held, leaving.is_closing) = (true, false);
            wait_for_lid(state, action);
        }
        if !leaving.is_held {
            return true;
        }
        // Text typed since comes first; meanwhile it serves.
        if leaving.is_closing && shell.holds_text() {
            leaving.is_closing = false;
            state.reopen();
        }
        let is_free = is_lid_open && !leaving.waits_for_work(state) && !shell.holds_text();
        // Screens dark by choice come on by the usual path.
        if is_free && self.is_dark && !self.is_lid_dark {
            self.light(shell, true);
        }
        let is_ready = is_free && self.is_lit();
        let Some(leaving) = &mut self.leaving else { return true };
        // Only now is new work refused: the wait is over.
        if !is_ready || !leaving.close(state) {
            leaving.lit_since = None;
            return false;
        }
        let since = *leaving.lit_since.get_or_insert(now);
        now.saturating_duration_since(since) >= RESTART_SETTLE
    }

    /// Says once that a held leave waits for writing jobs.
    fn log_work_wait(&mut self, state: &State) {
        if let Some(leaving) = &mut self.leaving
            && leaving.is_held
            && !leaving.is_wait_logged
            && leaving.waits_for_work(state)
        {
            leaving.is_wait_logged = true;
            let is_restart = leaving.action == Power::Restart;
            state.log(if is_restart { Note::restart_waits_for_work() } else { Note::launch_waits_for_work() });
        }
    }
}
