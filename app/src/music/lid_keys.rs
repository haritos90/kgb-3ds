//! Keys through a closed lid reach songs, never the screens.

use std::time::Instant;

use server::music::player::Command;
use ui::screens::Finger;

use crate::buttons::Buttons;
use crate::lights;
use crate::period::{LID_CHORD_WINDOW, PRESS_LIMIT, SERVICE_PATIENCE};
use crate::remote::{Console, Read};

const BOTH: Buttons = Buttons::L.union(Buttons::R);

/// How shoulder keys are intercepted while screens are dark.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Lit screens, or dark screens without active shoulder controls.
    Off,
    /// Closed lid: swallow lid-reachable keys; act when `is_on`.
    Lid { is_on: bool },
    /// Manual dark screens with live music: L and R act.
    Dark,
}

/// Screen and player switches needed when intercepting shoulder keys.
#[derive(Clone, Copy)]
pub struct Context {
    pub is_under_lid: bool,
    pub is_dark: bool,
    pub is_on: bool,
}

/// Active mode from closed lid, manual dark screens, and music.
pub fn mode(is_shut: bool, is_dark: bool, is_on: bool) -> Mode {
    if is_shut {
        Mode::Lid { is_on }
    } else if is_dark && is_on {
        Mode::Dark
    } else {
        Mode::Off
    }
}

/// Whether only keys a closed lid leaves in reach came.
pub fn could_pass(console: &Console) -> bool {
    let Read { down, up, held, .. } = console.keys;
    let keys = down | up | held;
    !keys.is_empty() && !lights::opens_lid(keys, keys) && console.finger == Finger::Up
}

/// Whether only L or R came, with no touch.
fn could_pass_dark(console: &Console) -> bool {
    let Read { down, up, held, .. } = console.keys;
    let keys = down | up | held;
    !keys.is_empty() && (keys - BOTH).is_empty() && console.finger == Finger::Up
}

/// Whether the lid decides who gets a new press.
fn needs_lid(console: &Console, context: Context) -> bool {
    // Under dark screens L and R act alike either way.
    let is_known = context.is_under_lid || (context.is_dark && context.is_on && could_pass_dark(console));
    !is_known && !console.keys.down.is_empty() && could_pass(console)
}

/// L previous, R next, both pause; each on its own.
#[derive(Default)]
pub struct LidKeys {
    /// Keys pressed down while closed, still eligible.
    armed: Buttons,
    /// When the oldest armed key came down.
    pressed_at: Option<Instant>,
    /// Both came down; nothing acts until both are up.
    is_chord: bool,
    /// Single release waiting briefly for a chord partner.
    deferred: Option<(Buttons, Instant)>,
    /// A press held back until the lid is read.
    kept: Option<(Instant, Read)>,
}

impl LidKeys {
    fn reset(&mut self) {
        self.armed = Buttons::empty();
        self.pressed_at = None;
        self.is_chord = false;
        self.deferred = None;
    }

    /// Under a shut lid, takes all of `console` for music.
    #[cfg(test)]
    pub fn take(&mut self, console: &mut Console, is_shut: bool, is_on: bool, now: Instant) -> Option<Command> {
        self.take_in(console, mode(is_shut, false, is_on), now)
    }

    /// A new press waits for the lid; others trust `last`.
    pub fn take_with_lid(
        &mut self,
        console: &mut Console,
        context: Context,
        now: Instant,
        last: bool,
        lid_since: impl FnOnce(Instant) -> Option<bool>,
    ) -> Option<Command> {
        let kept = self.kept.take();
        if let Some((_, keys)) = kept {
            console.keys = console.keys.after(keys);
        }
        let mut is_open = last;
        if needs_lid(console, context) {
            let since = kept.map_or(now, |(since, _)| since);
            let read = lid_since(since);
            if read.is_none() && now.saturating_duration_since(since) < SERVICE_PATIENCE {
                self.kept = Some((since, std::mem::take(&mut console.keys)));
                return None;
            }
            is_open = read.unwrap_or(last);
        }
        let is_shut = context.is_under_lid || !is_open;
        self.take_in(console, mode(is_shut, context.is_dark, context.is_on), now)
    }

    /// Whether a press is held back.
    pub fn is_waiting(&self) -> bool {
        self.kept.is_some()
    }

    /// Takes shoulder keys for music under dark screens.
    pub fn take_in(&mut self, console: &mut Console, active: Mode, now: Instant) -> Option<Command> {
        let (passes, is_on) = match active {
            Mode::Off => {
                self.reset();
                return None;
            }
            Mode::Lid { is_on } => (could_pass(console), is_on),
            Mode::Dark => (could_pass_dark(console), true),
        };
        if self.pressed_at.is_some_and(|at| now.saturating_duration_since(at) >= PRESS_LIMIT) {
            self.armed = Buttons::empty();
            self.pressed_at = None;
        }
        if !passes {
            let Read { down, up, held, .. } = console.keys;
            if !(down | up | held).is_empty() || console.finger != Finger::Up {
                self.reset();
                return None;
            }
            return self.take_matured(now).filter(|_| is_on);
        }
        let Read { down, up, held, .. } = console.keys;
        *console = Console { keys: Read::default(), finger: Finger::Up, stick: 0 };
        let mut command = self.take_matured(now);
        if self.is_chord {
            self.is_chord = held.intersects(BOTH);
            self.armed = mask(self.armed, held);
            if self.armed.is_empty() {
                self.pressed_at = None;
            }
            return command.filter(|_| is_on);
        }
        let fresh = mask(down, BOTH);
        if let Some((first, _)) = self.deferred
            && !fresh.is_empty()
        {
            if fresh != first {
                self.deferred = None;
                self.armed = Buttons::empty();
                self.pressed_at = None;
                self.is_chord = held.intersects(BOTH);
                return is_on.then_some(Command::Toggle);
            }
            self.deferred = None;
            command = single_command(first);
        }
        if !fresh.is_empty() {
            if self.armed.is_empty() {
                self.pressed_at = Some(now);
            }
            self.armed |= fresh;
        }
        if self.armed.contains(BOTH) && (held.contains(BOTH) || up.intersects(BOTH)) {
            self.is_chord = held.intersects(BOTH);
            self.armed = Buttons::empty();
            self.pressed_at = None;
            self.deferred = None;
            return is_on.then_some(Command::Toggle);
        }
        let released = mask(up, self.armed);
        self.armed = mask(self.armed, held);
        if self.armed.is_empty() {
            self.pressed_at = None;
        }
        if released == Buttons::L && !held.contains(Buttons::R) {
            self.deferred = Some((Buttons::L, now));
        } else if released == Buttons::R && !held.contains(Buttons::L) {
            self.deferred = Some((Buttons::R, now));
        }
        command.filter(|_| is_on)
    }

    fn take_matured(&mut self, now: Instant) -> Option<Command> {
        let (key, at) = self.deferred?;
        if now.saturating_duration_since(at) < LID_CHORD_WINDOW {
            return None;
        }
        self.deferred = None;
        single_command(key)
    }
}

fn mask(keys: Buttons, keep: Buttons) -> Buttons {
    Buttons::from_bits_truncate(keys.bits() & keep.bits())
}

fn single_command(key: Buttons) -> Option<Command> {
    if key == Buttons::L {
        Some(Command::Previous)
    } else if key == Buttons::R {
        Some(Command::Next)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
