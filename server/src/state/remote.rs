//! What the page and the app share: screens, lid, plan.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use super::State;
use crate::platform::Power;

/// A screens state or ask: none yet, off, on.
const UNKNOWN: u8 = 0;
const OFF: u8 = 1;
const ON: u8 = 2;

/// How the app is left once every Activity ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    Exit,
    Restart,
    PowerOff,
}

impl Leave {
    pub const ALL: [Leave; 3] = [Leave::Exit, Leave::Restart, Leave::PowerOff];

    /// Its word in the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Leave::Exit => "exit",
            Leave::Restart => "restart",
            Leave::PowerOff => "power_off",
        }
    }

    pub fn parse(word: &str) -> Option<Leave> {
        Leave::ALL.into_iter().find(|leave| leave.as_str() == word)
    }

    /// The console's power action; none for leaving the app.
    pub fn power(self) -> Option<Power> {
        match self {
            Leave::Exit => None,
            Leave::Restart => Some(Power::Reboot),
            Leave::PowerOff => Some(Power::Off),
        }
    }
}

fn lit_code(is_on: bool) -> u8 {
    if is_on { ON } else { OFF }
}

fn lit_of(code: u8) -> Option<bool> {
    (code != UNKNOWN).then_some(code == ON)
}

#[derive(Default)]
pub(super) struct Remote {
    /// The screens as the app last lit them.
    lit: AtomicU8,
    /// An ask from the page that the app takes.
    asked_lit: AtomicU8,
    /// The lid as the app last read it.
    is_lid_closed: AtomicBool,
    /// The console's editor holds text not saved yet.
    holds_text: AtomicBool,
    /// The plan: zero for none, else its place plus one.
    plan: AtomicU8,
    /// Moves on each change of `plan`.
    plan_stamp: AtomicU32,
}

impl State {
    /// Asks the app to light or darken the screens.
    pub fn ask_screens(&self, is_on: bool) {
        self.remote.asked_lit.store(lit_code(is_on), Ordering::Relaxed);
    }

    /// The page's ask for the screens, once.
    pub fn take_screens_asked(&self) -> Option<bool> {
        lit_of(self.remote.asked_lit.swap(UNKNOWN, Ordering::Relaxed))
    }

    /// Notes whether the screens are lit.
    pub fn show_screens(&self, is_lit: bool) {
        self.remote.lit.store(lit_code(is_lit), Ordering::Relaxed);
    }

    /// Whether the screens are lit; none before the app tells.
    pub fn screens(&self) -> Option<bool> {
        lit_of(self.remote.lit.load(Ordering::Relaxed))
    }

    /// Notes whether the lid is closed.
    pub fn show_lid_closed(&self, is_closed: bool) {
        self.remote.is_lid_closed.store(is_closed, Ordering::Relaxed);
    }

    /// Whether the lid was closed when the app last looked.
    pub fn is_lid_closed(&self) -> bool {
        self.remote.is_lid_closed.load(Ordering::Relaxed)
    }

    /// Notes whether leaving would lose text typed here.
    pub fn show_unsaved_text(&self, is_held: bool) {
        self.remote.holds_text.store(is_held, Ordering::Relaxed);
    }

    /// Whether it would when the app last looked.
    pub fn holds_unsaved_text(&self) -> bool {
        self.remote.holds_text.load(Ordering::Relaxed)
    }

    /// What follows once every Activity ends.
    pub fn when_done(&self) -> Option<Leave> {
        let at = usize::from(self.remote.plan.load(Ordering::Relaxed));
        at.checked_sub(1).and_then(|at| Leave::ALL.get(at).copied())
    }

    /// Plans `leave`, or nothing, for once every Activity ends.
    pub fn plan_when_done(&self, leave: Option<Leave>) {
        let at = leave.and_then(|leave| Leave::ALL.iter().position(|known| *known == leave));
        self.remote.plan.store(at.map_or(0, |at| at as u8 + 1), Ordering::Relaxed);
        self.remote.plan_stamp.fetch_add(1, Ordering::Relaxed);
    }

    /// Moves on each change of the plan.
    pub fn when_done_stamp(&self) -> u32 {
        self.remote.plan_stamp.load(Ordering::Relaxed)
    }
}
