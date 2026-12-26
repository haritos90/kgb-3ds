//! The PINs that turn: six random digits each half-minute window.

use std::io;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{Realm, State};
use crate::config::{Pin, RetiredPins};
use crate::lock::LockExt;
use crate::period::PIN_TURN;

/// PINs kept: the one shown, the one before, ten expired.
const KEPT_PINS: u64 = 12;
/// A PIN is taken in its window and the next.
const TAKEN_WINDOWS: u64 = 2;

/// One window's PIN.
#[derive(Clone, Copy)]
struct Drawn {
    window: u64,
    pin: Pin,
    /// Shown before a sign-out or NAND access moved: expired.
    is_spent: bool,
    /// The address it opened NAND for, and opens for alone.
    opener: Option<IpAddr>,
}

impl Drawn {
    /// Whether it may still open for whoever comes.
    fn is_free(&self) -> bool {
        !self.is_spent && self.opener.is_none()
    }
}

/// What a typed PIN is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Typed {
    /// The PIN shown now or the one before.
    Taken,
    /// Of the five minutes before those, or retired.
    Expired,
    Wrong,
}

/// The PIN shown now and its window's time left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShownPin {
    pub pin: Pin,
    pub left: Duration,
}

/// The PINs drawn for each realm, in memory only.
#[derive(Default)]
pub(super) struct Pins {
    // One lock: a draw for one realm avoids the other's.
    drawn: Mutex<Drawer>,
}

/// Each realm's PINs, oldest first.
#[derive(Default)]
struct Drawer {
    page: Vec<Drawn>,
    nand: Vec<Drawn>,
}

impl Drawer {
    fn of(&self, realm: Realm) -> &Vec<Drawn> {
        match realm {
            Realm::Normal => &self.page,
            Realm::Nand => &self.nand,
        }
    }

    fn of_mut(&mut self, realm: Realm) -> &mut Vec<Drawn> {
        match realm {
            Realm::Normal => &mut self.page,
            Realm::Nand => &mut self.nand,
        }
    }

    /// Every PIN kept, of both realms.
    fn kept(&self) -> impl Iterator<Item = &Drawn> {
        self.page.iter().chain(&self.nand)
    }

    /// The window now: a later window shown is now.
    fn current(&self, window: u64) -> u64 {
        self.kept().map(|old| old.window).fold(window, u64::max)
    }

    /// The newest PIN, while `window` needs no other.
    fn standing(&self, realm: Realm, window: u64) -> Option<Pin> {
        // A window already drawn, or behind the newest, draws nothing.
        let newest = self.of(realm).last().filter(|newest| newest.window >= window && newest.is_free());
        newest.map(|newest| newest.pin)
    }
}

impl Pins {
    /// The PIN of `window`, drawn when first asked for.
    fn pin(
        &self,
        realm: Realm,
        window: u64,
        retired: impl Iterator<Item = Pin>,
        mut random: impl FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<Pin> {
        let drawer = self.drawn.locked();
        if let Some(pin) = drawer.standing(realm, window) {
            return Ok(pin);
        }
        // A PIN kept, even expired, would open again.
        let mut taken: Vec<Pin> = drawer.kept().map(|old| old.pin).chain(retired).collect();
        drop(drawer);
        loop {
            // The system draws it, so nobody waits at the lock.
            let pin = Pin::new_besides(&taken, &mut random)?;
            let mut drawer = self.drawn.locked();
            // Another may have been drawn meanwhile, or this very one.
            if let Some(pin) = drawer.standing(realm, window) {
                return Ok(pin);
            }
            if drawer.kept().any(|old| old.pin == pin) {
                taken.push(pin);
                continue;
            }
            let window = drawer.current(window);
            let drawn = drawer.of_mut(realm);
            drawn.retain(|old| window - old.window < KEPT_PINS);
            // A window may draw more than once: count too.
            let excess = drawn.len().saturating_sub(usize::try_from(KEPT_PINS - 1).unwrap_or(usize::MAX));
            drawn.drain(..excess);
            drawn.push(Drawn { window, pin, is_spent: false, opener: None });
            return Ok(pin);
        }
    }

    /// Whether NAND's `typed` is `ip`'s, the first to open.
    fn claim(&self, typed: &str, ip: IpAddr) -> bool {
        let mut drawer = self.drawn.locked();
        let claimed = drawer.nand.iter_mut().rev().find(|drawn| drawn.pin.matches(typed));
        claimed.is_some_and(|drawn| *drawn.opener.get_or_insert(ip) == ip)
    }

    /// `realm`'s newest PIN drawn, drawing none.
    fn newest(&self, realm: Realm) -> Option<Pin> {
        self.drawn.locked().of(realm).last().map(|newest| newest.pin)
    }

    fn now(&self, window: u64) -> u64 {
        self.drawn.locked().current(window)
    }

    /// What `typed` is in `window`, timed alike whatever matches.
    fn typed(&self, realm: Realm, window: u64, typed: &str, retired: &RetiredPins) -> Typed {
        let drawer = self.drawn.locked();
        let window = drawer.current(window);
        // Bits, not booleans: no match ends a fold early.
        let retired = retired.pins().fold(0_u8, |found, pin| found | u8::from(pin.matches(typed)));
        let (taken, expired) = drawer.of(realm).iter().fold((0_u8, retired), |(taken, expired), old| {
            let age = window - old.window;
            let is_match = u8::from(old.pin.matches(typed));
            let is_taken = u8::from(age < TAKEN_WINDOWS) & u8::from(!old.is_spent);
            let is_kept = u8::from(age < KEPT_PINS);
            (taken | (is_match & is_taken), expired | (is_match & (is_taken ^ 1) & is_kept))
        });
        if taken == 1 {
            Typed::Taken
        } else if expired == 1 {
            Typed::Expired
        } else {
            Typed::Wrong
        }
    }

    fn clear(&self, realm: Realm) {
        self.drawn.locked().of_mut(realm).clear();
    }

    fn spend(&self, realm: Realm) {
        self.drawn.locked().of_mut(realm).iter_mut().for_each(|old| old.is_spent = true);
    }
}

/// The window `now` falls in, counted from `started`.
fn window(started: Instant, now: Instant) -> u64 {
    now.saturating_duration_since(started).as_secs() / PIN_TURN.as_secs()
}

/// What is left of `now`'s window.
fn left(started: Instant, now: Instant) -> Duration {
    let into = now.saturating_duration_since(started).as_millis() % PIN_TURN.as_millis();
    PIN_TURN.saturating_sub(Duration::from_millis(u64::try_from(into).unwrap_or_default()))
}

impl State {
    /// The page PIN at `now`; none while PIN is off.
    pub fn page_pin(
        &self,
        now: Instant,
        random: impl FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<Option<ShownPin>> {
        self.shown_pin(Realm::Normal, now, random)
    }

    /// The NAND PIN at `now`, while NAND access is on.
    pub fn nand_pin(
        &self,
        now: Instant,
        random: impl FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<Option<ShownPin>> {
        self.shown_pin(Realm::Nand, now, random)
    }

    fn shown_pin(
        &self,
        realm: Realm,
        now: Instant,
        random: impl FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<Option<ShownPin>> {
        let settings = self.settings();
        if !realm.is_guarded(&settings) {
            return Ok(None);
        }
        let left = left(self.started, now);
        // Drawn only while the console's lit screens show it.
        if self.screens() != Some(true) {
            return Ok(self.pins.newest(realm).map(|pin| ShownPin { pin, left }));
        }
        // Neither realm draws one that programs still send.
        let nand = self.retired_nand_pins();
        let retired = settings.retired_pin.into_iter().chain(nand.pins());
        let pin = self.pins.pin(realm, window(self.started, now), retired, random)?;
        Ok(Some(ShownPin { pin, left }))
    }

    /// What `typed` is as `realm`'s PIN at `now`.
    pub(crate) fn typed_pin(&self, realm: Realm, typed: &str, now: Instant) -> Typed {
        let retired = match realm {
            Realm::Normal => RetiredPins::first_of(self.settings().retired_pin),
            Realm::Nand => self.retired_nand_pins(),
        };
        self.pins.typed(realm, window(self.started, now), typed, &retired)
    }

    /// NAND PINs used lately; each use draws another.
    pub fn used_nand_pins(&self) -> usize {
        self.pins.drawn.locked().nand.iter().filter(|drawn| drawn.opener.is_some()).count()
    }

    /// Whether NAND PIN `typed` is `ip`'s, claimed if free.
    pub(crate) fn claim_nand_pin(&self, typed: &str, ip: IpAddr) -> bool {
        self.pins.claim(typed, ip)
    }

    /// The PINs' window at `now`, counted from the start.
    pub(crate) fn pin_window(&self, now: Instant) -> u64 {
        self.pins.now(window(self.started, now))
    }

    /// No PIN drawn before opens anything.
    pub(super) fn forget_page_pins(&self) {
        self.pins.clear(Realm::Normal);
    }

    /// `realm`'s PINs answer expired; the next is drawn anew.
    pub(super) fn spend_pins(&self, realm: Realm) {
        self.pins.spend(realm);
    }
}

#[cfg(test)]
mod tests;
