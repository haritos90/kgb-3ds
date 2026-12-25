//! Backlight, lid and leaving, worked out from plain inputs.

mod leave;
#[cfg(test)]
mod tests;

use std::io;
use std::time::{Duration, Instant};

use server::platform::Power;
use server::state::{Note, State};
use ui::fade::Fade;

use self::leave::Leaving;
use crate::buttons::Buttons;
use crate::period::{
    DARK_FADE_FRAMES, DARK_STEP, LID_EVERY, LID_LISTEN_STEP, LID_PROVED_OPEN, LIGHT_AGAIN, LIGHT_BY_PRESS_EVERY,
    POCKET_PAUSE_GRACE, SERVING_GRACE,
};

/// The keys a closed lid leaves in reach.
const UNDER_A_LID: Buttons = Buttons::L.union(Buttons::R).union(Buttons::ZL).union(Buttons::ZR);

/// What the lights ask of the console.
pub trait Shell {
    /// Orders both backlights on or off, without waiting.
    fn order_light(&mut self, is_on: bool);
    /// How the newest order ended, told once.
    fn take_light_answer(&mut self) -> Option<io::Result<()>>;
    /// Open unless the last read said closed; reads when due.
    fn is_lid_open(&mut self, now: Instant) -> bool;
    /// The next look schedules a background lid read.
    fn refresh_lid(&mut self);
    /// Reads the lid synchronously now and refreshes cached state.
    fn refresh_lid_now(&mut self, now: Instant) -> bool;
    fn is_home_allowed(&self) -> bool;
    fn set_home_allowed(&mut self, is_on: bool);
    fn set_sleep_allowed(&mut self, is_on: bool);
    /// Whether HOME or POWER asks for the HOME Menu.
    fn is_jump_asked(&self) -> bool;
    /// Whether HOME was pressed while held off, told once.
    fn take_home_rejected(&mut self) -> bool;
    /// Goes to the HOME Menu; returns when back.
    fn jump(&mut self);
    /// The screens say that the button waits.
    fn say_jump_waits(&mut self);
    /// The screens came back: drawn whole, with fresh readings.
    fn relit(&mut self);
    /// Darkens what both screens show by `share` of 255.
    fn dim(&mut self, share: u32);
    /// The time after the calls above.
    fn now(&self) -> Instant;
    /// A held power request was replaced or dropped.
    fn drop_power(&mut self, _action: &Power) {}
    /// Whether the editor's text would be lost now.
    fn holds_text(&self) -> bool;
    /// The wanted server stayed away: a closed lid sleeps now.
    fn sleeps_unserved(&mut self) {}
}

/// How a server that a lid should not stop stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    /// Switched off, or the lid may stop it.
    #[default]
    Unwanted,
    /// Wanted, but Wi-Fi is gone or it did not start.
    Away,
    /// Starting, or letting the last one go.
    Coming,
    Here,
}

/// A wanted server is not there.
struct Outage {
    /// Keeps the console awake until then.
    until: Instant,
    /// Whether the log said that the console sleeps.
    is_told: bool,
}

/// What became of the last press for the HOME Menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HomePress {
    Heeded,
    /// Until nothing is written; the screens said so.
    Waits,
    /// The same for HOME, which the system forgets.
    WaitsForHome,
}

/// A frame's keys and taps, as the lights read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    /// Any key or tap, enough to light dark screens.
    pub wakes: bool,
    /// A key or tap no closed lid lets through.
    pub opens: bool,
    /// Any key, repeat or tap at all.
    pub is_any: bool,
}

/// What running work asks of HOME, sleep and the lid.
#[derive(Clone, Copy, Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct Work {
    pub is_writing: bool,
    /// All that writes waits for an answer; it may sleep.
    pub is_asking: bool,
    /// The button test reads HOME itself.
    pub is_testing: bool,
    /// The server that a closed lid should not stop.
    pub server: Presence,
    /// A song plays; sleep would stop it.
    pub is_playing: bool,
    /// Keys under a closed lid reach the player.
    pub is_listening: bool,
    /// Paused playback with headphones may resume under lid.
    pub can_pocket_resume: bool,
}

/// How the loop waits before its next pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// One vertical blank.
    Frame,
    /// Dark and idle: one sleep, no blanks.
    Sleep(Duration),
}

/// Whether a key or tap shows the lid is open.
pub fn opens_lid(down: Buttons, held: Buttons) -> bool {
    !((down | held) - UNDER_A_LID).is_empty()
}

/// An order of the backlight that may still fail.
struct Ordered {
    is_on: bool,
    /// The lid's orders are made again, unlogged.
    is_logged: bool,
    /// `is_dark` and `is_lid_dark` as they were.
    before: (bool, bool),
}

/// The screens: lit, dark by choice, or under the lid.
pub struct Lights {
    /// Off by SELECT, by idling, or by asking.
    is_dark: bool,
    /// Off under a closed lid while work keeps it awake.
    is_lid_dark: bool,
    /// Taken for done, until its answer says otherwise.
    ordered: Option<Ordered>,
    is_sleep_allowed: bool,
    /// The backlight is asked for again then.
    due: Option<Instant>,
    /// The last time a press asked.
    pressed: Instant,
    /// A press proved the lid open until then.
    open_until: Option<Instant>,
    /// The last key or touch; idle time counts from it.
    last_input: Instant,
    leaving: Option<Leaving>,
    /// Lit screens easing to black before the backlight goes off.
    fading: Option<Fade>,
    /// The wait between passes while the lid hides the screens.
    lid_step: Duration,
    /// The wait between passes while screens are manually dark.
    dark_step: Duration,
    /// Paused pocket playback keeps awake until this time.
    pocket_until: Option<Instant>,
    /// Since the wanted server last ran; one grace for each.
    outage: Option<Outage>,
    home_press: HomePress,
}

impl Lights {
    /// The app has just lit the screens.
    pub fn starting(now: Instant) -> Lights {
        Lights {
            is_dark: false,
            is_lid_dark: false,
            ordered: None,
            is_sleep_allowed: true,
            due: Some(now + LIGHT_AGAIN),
            pressed: now,
            open_until: None,
            last_input: now,
            leaving: None,
            fading: None,
            lid_step: LID_EVERY,
            dark_step: DARK_STEP,
            pocket_until: None,
            outage: None,
            home_press: HomePress::Heeded,
        }
    }

    pub fn is_lit(&self) -> bool {
        !self.is_dark && !self.is_lid_dark
    }

    /// Dark by choice, not by the lid.
    pub fn is_dark(&self) -> bool {
        self.is_dark
    }

    /// Dark because the lid is closed.
    pub fn is_under_lid(&self) -> bool {
        self.is_lid_dark
    }

    /// Lit, but easing to black.
    pub fn is_fading(&self) -> bool {
        self.fading.is_some()
    }

    /// Chords need lit screens and a lid read open now.
    pub fn admits_chord(&mut self, shell: &mut impl Shell, now: Instant) -> bool {
        self.is_lit() && shell.refresh_lid_now(now)
    }

    /// Open as read, or as a recent press proved.
    fn is_lid_open(&self, shell: &mut impl Shell, now: Instant) -> bool {
        shell.is_lid_open(now) || self.open_until.is_some_and(|until| now < until)
    }

    /// Turns the screens on or off, ending any fade.
    pub fn light(&mut self, shell: &mut impl Shell, is_on: bool) {
        self.fading = None;
        self.order(shell, is_on, true);
        self.is_dark = !is_on;
        if is_on {
            self.relit(shell);
        }
    }

    /// Orders the backlight; the caller then notes the new state.
    fn order(&mut self, shell: &mut impl Shell, is_on: bool, is_logged: bool) {
        // Orders not answered yet fail together.
        let before = self.ordered.take().map_or((self.is_dark, self.is_lid_dark), |ordered| ordered.before);
        self.ordered = Some(Ordered { is_on, is_logged, before });
        shell.order_light(is_on);
    }

    /// Takes a failed order back, and logs it.
    fn heed_light_answer(&mut self, shell: &mut impl Shell, state: &State) {
        let Some(answer) = shell.take_light_answer() else { return };
        let (Some(ordered), Err(error)) = (self.ordered.take(), answer) else { return };
        (self.is_dark, self.is_lid_dark) = ordered.before;
        if ordered.is_logged {
            let note = if ordered.is_on { Note::screens_on_failed } else { Note::screens_off_failed };
            state.log(note(&error));
        }
    }

    fn relit(&mut self, shell: &mut impl Shell) {
        shell.relit();
        let now = shell.now();
        self.last_input = now;
        self.due = Some(now + LIGHT_AGAIN);
    }

    /// Back from HOME: idle time starts again.
    pub fn resumed(&mut self, now: Instant) {
        self.last_input = now;
    }

    /// A frame's start: the backlight, a power request, leaving.
    pub fn begin_frame(
        &mut self,
        shell: &mut impl Shell,
        state: &State,
        (input, now): (Input, Instant),
        take_power: impl FnOnce() -> Option<Power>,
    ) -> bool {
        self.heed_light_answer(shell, state);
        self.keep_lit(shell, input, now);
        self.heed_power_request(shell, state, now, take_power);
        if self.is_due_to_leave(shell, state, now) {
            return true;
        }
        if input.wakes || input.is_any {
            self.last_input = now;
        }
        false
    }

    /// Back from sleep: lit, unless the lid keeps them dark.
    pub fn woke(&mut self, shell: &mut impl Shell) {
        if !self.is_lid_dark {
            self.light(shell, true);
        }
    }

    /// Fades lit screens to black; a closed lid skips it.
    pub fn darken(&mut self, shell: &mut impl Shell, now: Instant) {
        if self.fading.is_some() {
            return;
        }
        if self.is_lit() && self.is_lid_open(shell, now) {
            self.fading = Some(Fade::new(DARK_FADE_FRAMES));
        } else {
            self.light(shell, false);
        }
    }

    /// Darkens a frame of a fade; true while it lasts.
    pub fn fade(&mut self, shell: &mut impl Shell) -> bool {
        let Some(share) = self.fading.as_mut().map(Iterator::next) else { return false };
        // A lid closed meanwhile darkened them already.
        if self.is_lid_dark {
            (self.fading, self.is_dark) = (None, true);
            return false;
        }
        match share {
            Some(share) => shell.dim(share),
            None => self.light(shell, false),
        }
        share.is_some()
    }

    /// A press on dark or fading screens only lights them.
    pub fn wake_by_press(&mut self, shell: &mut impl Shell, wakes: bool) -> bool {
        if wakes && self.fading.take().is_some() {
            self.relit(shell);
            return true;
        }
        let is_woken = wakes && self.is_dark && !self.is_lid_dark;
        if is_woken {
            self.light(shell, true);
        }
        is_woken
    }

    /// Asks for the backlight again; one call may be lost.
    fn keep_lit(&mut self, shell: &mut impl Shell, input: Input, now: Instant) {
        // Such a press cannot come from under a closed lid.
        if input.opens {
            self.open_until = Some(now + LID_PROVED_OPEN);
            if self.is_lid_dark {
                shell.refresh_lid();
            }
        }
        if !self.is_lit() {
            return;
        }
        let is_due = self.due.is_some_and(|due| now >= due);
        let is_pressed = input.wakes && now.saturating_duration_since(self.pressed) >= LIGHT_BY_PRESS_EVERY;
        if !is_due && !is_pressed {
            return;
        }
        (self.due, self.pressed) = (None, now);
        self.order(shell, true, true);
    }

    /// Time left before idle screens go dark; zero once dark.
    pub fn dark_in(&self, now: Instant, (after, holds): (Option<Duration>, bool)) -> Option<Duration> {
        if !self.is_lit() {
            return Some(Duration::ZERO);
        }
        let idle = if holds { Duration::ZERO } else { now.saturating_duration_since(self.last_input) };
        after.map(|after| after.saturating_sub(idle))
    }

    /// Turns lit screens off as SELECT does, once idle enough.
    pub fn dim_when_idle(&mut self, shell: &mut impl Shell, now: Instant, (after, holds): (Option<Duration>, bool)) {
        if !self.is_lit() || holds || self.fading.is_some() {
            return;
        }
        let Some(after) = after else { return };
        if now.saturating_duration_since(self.last_input) >= after {
            // A switch that failed waits a whole period again.
            self.last_input = now;
            self.darken(shell, now);
        }
    }

    /// Goes to HOME when asked, once nothing is written.
    pub fn heed_jump(&mut self, shell: &mut impl Shell, state: &State) {
        let is_home = shell.take_home_rejected() || self.home_press == HomePress::WaitsForHome;
        let is_asked = is_home || shell.is_jump_asked();
        let press = match is_home {
            _ if !is_asked || !state.is_writing() => HomePress::Heeded,
            true => HomePress::WaitsForHome,
            false => HomePress::Waits,
        };
        let before = std::mem::replace(&mut self.home_press, press);
        match press {
            HomePress::Waits | HomePress::WaitsForHome if before == HomePress::Heeded => {
                // Dark screens would hide the note.
                if self.is_dark && !self.is_lid_dark {
                    self.light(shell, true);
                }
                shell.say_jump_waits();
            }
            HomePress::Heeded if is_asked => shell.jump(),
            HomePress::Waits | HomePress::WaitsForHome | HomePress::Heeded => {}
        }
    }

    /// Whether the server, or a grace for it, prevents sleep.
    fn is_kept_for(&mut self, server: Presence, now: Instant) -> bool {
        match server {
            Presence::Unwanted | Presence::Here => {
                self.outage = None;
                server == Presence::Here
            }
            Presence::Away | Presence::Coming => {
                let outage = self.outage.get_or_insert(Outage { until: now + SERVING_GRACE, is_told: false });
                server == Presence::Coming || now < outage.until
            }
        }
    }

    /// Keeps HOME, sleep and the lid from breaking running work.
    pub fn guard_work(&mut self, shell: &mut impl Shell, work: Work, now: Instant) {
        let hold = work.is_writing || work.is_testing;
        if shell.is_home_allowed() == hold {
            shell.set_home_allowed(!hold);
        }
        let pocket_ready = work.can_pocket_resume && !shell.is_lid_open(now);
        if !pocket_ready {
            self.pocket_until = None;
        } else if self.pocket_until.is_none() {
            self.pocket_until = Some(now + POCKET_PAUSE_GRACE);
        }
        let pocket_awake = self.pocket_until.is_some_and(|until| now < until);
        let is_served = self.is_kept_for(work.server, now);
        let is_at_work = work.is_writing && !work.is_asking;
        let keep_awake = is_served || is_at_work || work.is_playing || pocket_awake;
        // Keys under dark screens want a quick answer.
        self.lid_step = if work.is_listening { LID_LISTEN_STEP } else { LID_EVERY };
        self.dark_step = if work.is_listening { LID_LISTEN_STEP } else { DARK_STEP };
        let mut fresh_open = None;
        if self.is_sleep_allowed == keep_awake {
            self.is_sleep_allowed = !keep_awake;
            shell.set_sleep_allowed(self.is_sleep_allowed);
            if keep_awake {
                // The lid matters from now on: read it at once.
                fresh_open = Some(shell.refresh_lid_now(now));
            } else {
                shell.refresh_lid();
            }
        }
        let is_open =
            fresh_open.unwrap_or_else(|| shell.is_lid_open(now)) || self.open_until.is_some_and(|until| now < until);
        let may_tell = !keep_awake && !is_open;
        if may_tell && self.outage.as_mut().is_some_and(|outage| !std::mem::replace(&mut outage.is_told, true)) {
            shell.sleeps_unserved();
        }
        let closed = keep_awake && !is_open;
        // An order that failed is made again each frame.
        if closed != self.is_lid_dark {
            self.order(shell, !closed && !self.is_dark, false);
            self.is_lid_dark = closed;
            if !closed {
                self.relit(shell);
            }
        }
    }

    /// Dark and idle: fewer wakeups; a closed lid is awaited.
    pub fn wait(&self, is_full: bool) -> Wait {
        match (is_full, self.is_lid_dark) {
            (true, _) => Wait::Frame,
            (false, true) => Wait::Sleep(self.lid_step),
            (false, false) => Wait::Sleep(self.dark_step),
        }
    }
}
