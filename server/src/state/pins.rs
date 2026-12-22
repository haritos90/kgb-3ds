//! The PINs that turn: six random digits each half-minute window.

use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{Realm, State};
use crate::config::Pin;
use crate::lock::LockExt;
use crate::period::PAGE_PIN_WINDOW;

/// PINs kept: the one shown, the one before, ten expired.
const KEPT_PINS: u64 = 12;
/// A PIN is taken in its window and the next.
const TAKEN_WINDOWS: u64 = 2;

/// One window's PIN.
#[derive(Clone, Copy)]
struct Drawn {
    window: u64,
    pin: Pin,
    /// Shown before every browser was signed out: expired.
    is_spent: bool,
}

/// What a typed PIN is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Typed {
    /// The PIN shown now or the one before.
    Taken,
    /// Of the five minutes before those, or set by hand.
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
}

impl Pins {
    /// The PIN of `window`, drawn when first asked for.
    fn pin(
        &self,
        realm: Realm,
        window: u64,
        besides: [Option<Pin>; 2],
        random: impl FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<Pin> {
        let mut drawer = self.drawn.locked();
        let newest = drawer.of(realm).last().copied();
        // A window already drawn, or behind the newest, draws nothing.
        if let Some(newest) = newest.filter(|newest| newest.window >= window && !newest.is_spent) {
            return Ok(newest.pin);
        }
        let window = drawer.current(window);
        // A PIN kept, even expired, would open again.
        let taken: Vec<Pin> = drawer.kept().map(|old| old.pin).chain(besides.into_iter().flatten()).collect();
        let pin = Pin::new_besides(&taken, random)?;
        let drawn = drawer.of_mut(realm);
        drawn.retain(|old| window - old.window < KEPT_PINS);
        // Sign out all draws again within a window: count too.
        let excess = drawn.len().saturating_sub(usize::try_from(KEPT_PINS - 1).unwrap_or(usize::MAX));
        drawn.drain(..excess);
        drawn.push(Drawn { window, pin, is_spent: false });
        Ok(pin)
    }

    /// `realm`'s newest PIN drawn, drawing none.
    fn newest(&self, realm: Realm) -> Option<Pin> {
        self.drawn.locked().of(realm).last().map(|newest| newest.pin)
    }

    /// Every page PIN kept in memory, oldest first.
    fn kept(&self) -> Vec<Pin> {
        self.drawn.locked().page.iter().map(|old| old.pin).collect()
    }

    fn now(&self, window: u64) -> u64 {
        self.drawn.locked().current(window)
    }

    /// What `typed` is in `window`, timed alike whatever matches.
    fn typed(&self, realm: Realm, window: u64, typed: &str, retired: Option<Pin>) -> Typed {
        let drawer = self.drawn.locked();
        let window = drawer.current(window);
        let retired = retired.map_or(0, |pin| u8::from(pin.matches(typed)));
        // Bits, not booleans: no match ends the fold early.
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
    now.saturating_duration_since(started).as_secs() / PAGE_PIN_WINDOW.as_secs()
}

/// What is left of `now`'s window.
fn left(started: Instant, now: Instant) -> Duration {
    let into = now.saturating_duration_since(started).as_millis() % PAGE_PIN_WINDOW.as_millis();
    PAGE_PIN_WINDOW.saturating_sub(Duration::from_millis(u64::try_from(into).unwrap_or_default()))
}

impl State {
    /// The page PIN at `now`; none while PIN is off.
    pub fn page_pin(
        &self,
        now: Instant,
        random: impl FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<Option<ShownPin>> {
        let settings = self.settings();
        if !settings.is_pin_enabled {
            return Ok(None);
        }
        let left = left(self.started, now);
        // Drawn only while the console's lit screens show it.
        if self.screens() != Some(true) {
            return Ok(self.pins.newest(Realm::Normal).map(|pin| ShownPin { pin, left }));
        }
        let besides = [settings.nand_pin, settings.retired_pin];
        let pin = self.pins.pin(Realm::Normal, window(self.started, now), besides, random)?;
        Ok(Some(ShownPin { pin, left }))
    }

    /// What `typed` is as a page PIN at `now`.
    pub(crate) fn typed_page_pin(&self, typed: &str, now: Instant) -> Typed {
        self.pins.typed(Realm::Normal, window(self.started, now), typed, self.settings().retired_pin)
    }

    /// The PINs' window at `now`, counted from the start.
    pub(crate) fn pin_window(&self, now: Instant) -> u64 {
        self.pins.now(window(self.started, now))
    }

    /// Page PINs kept in memory.
    pub fn kept_page_pins(&self) -> Vec<Pin> {
        self.pins.kept()
    }

    /// No PIN drawn before opens anything.
    pub(super) fn forget_page_pins(&self) {
        self.pins.clear(Realm::Normal);
    }

    /// PINs drawn before answer expired; a new one is drawn.
    pub(super) fn spend_page_pins(&self) {
        self.pins.spend(Realm::Normal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use crate::config::Settings;

    /// A draw that spells `number` in its first bytes.
    fn spelling(number: u32) -> impl FnMut(&mut [u8]) -> io::Result<()> {
        move |bytes| {
            bytes.fill(0);
            bytes[..4].copy_from_slice(&number.to_be_bytes());
            Ok(())
        }
    }

    /// A state whose screens are lit, so PINs are drawn.
    fn lit(settings: &Settings) -> Arc<State> {
        let state = State::new(*settings);
        state.show_screens(true);
        state
    }

    fn at(state: &State, seconds: u64) -> Instant {
        state.started + Duration::from_secs(seconds)
    }

    #[test]
    fn a_pin_is_taken_in_two_windows_and_expired_for_ten_more() {
        let state = lit(&Settings::default());
        let shown = state.page_pin(at(&state, 29), spelling(482_913)).unwrap().unwrap();
        assert_eq!((shown.pin.as_str(), shown.left), ("482913", Duration::from_secs(1)));
        let typed = |seconds| state.typed_page_pin("482913", at(&state, seconds));
        assert_eq!([typed(0), typed(29), typed(30), typed(59)], [Typed::Taken; 4]);
        assert_eq!([typed(60), typed(150), typed(359)], [Typed::Expired; 3]);
        assert_eq!([typed(360), typed(3600)], [Typed::Wrong; 2]);
        assert_eq!(state.typed_page_pin("482914", at(&state, 10)), Typed::Wrong);
        assert_eq!(state.typed_page_pin("48291", at(&state, 10)), Typed::Wrong);
    }

    #[test]
    fn each_window_draws_once_and_never_repeats_the_one_before_or_the_nand_pin() {
        let state = lit(&Settings { nand_pin: Pin::parse("000007"), ..Settings::default() });
        let first = state.page_pin(at(&state, 1), spelling(5)).unwrap().unwrap();
        // The same window answers the same PIN, whatever the draw.
        assert_eq!(state.page_pin(at(&state, 29), spelling(6)).unwrap().unwrap().pin, first.pin);
        let mut draws = [5, 7, 8].into_iter();
        let mut drawn = |bytes: &mut [u8]| spelling(draws.next().unwrap())(bytes);
        let second = state.page_pin(at(&state, 30), &mut drawn).unwrap().unwrap();
        assert_eq!((first.pin.as_str(), second.pin.as_str()), ("000005", "000008"));
        assert_eq!(second.left, PAGE_PIN_WINDOW);
        let broken = state.page_pin(at(&state, 60), |_| Err(io::ErrorKind::Unsupported.into()));
        assert!(broken.is_err());
        // A source stuck on one value fails rather than spin.
        assert!(state.page_pin(at(&state, 60), spelling(8)).is_err());
    }

    #[test]
    fn a_pin_shown_for_a_later_window_moves_the_window_on() {
        let state = lit(&Settings::default());
        state.page_pin(at(&state, 1), spelling(111_111)).unwrap();
        state.page_pin(at(&state, 61), spelling(222_222)).unwrap();
        assert_eq!((state.pin_window(at(&state, 2)), state.pin_window(at(&state, 120))), (2, 4));
        assert_eq!(state.typed_page_pin("111111", at(&state, 2)), Typed::Expired);
        assert_eq!(state.typed_page_pin("222222", at(&state, 2)), Typed::Taken);
        assert_eq!(state.typed_page_pin("222222", at(&state, 95)), Typed::Taken);
        assert_eq!(state.typed_page_pin("222222", at(&state, 120)), Typed::Expired);
    }

    #[test]
    fn twelve_pins_are_kept_and_none_while_pin_is_off() {
        let state = lit(&Settings::default());
        for n in 0..20u32 {
            state.page_pin(at(&state, u64::from(n) * 30), spelling(100 + n)).unwrap();
        }
        assert_eq!(state.pins.drawn.locked().page.len() as u64, KEPT_PINS);
        let now = at(&state, 19 * 30);
        assert_eq!(state.typed_page_pin("000119", now), Typed::Taken);
        assert_eq!(state.typed_page_pin("000118", now), Typed::Taken);
        assert_eq!(state.typed_page_pin("000117", now), Typed::Expired);
        assert_eq!(state.typed_page_pin("000107", now), Typed::Wrong);
        state.edit_settings(|settings| settings.is_pin_enabled = false);
        assert_eq!(state.page_pin(now, spelling(1)).unwrap(), None);
        assert_eq!(state.typed_page_pin("000119", now), Typed::Wrong, "turning PIN off forgets them");
    }

    /// A draw offering `numbers` in turn.
    fn offering<const N: usize>(numbers: [u32; N]) -> impl FnMut(&mut [u8]) -> io::Result<()> {
        let mut offers = numbers.into_iter();
        move |bytes| spelling(offers.next().unwrap_or_default())(bytes)
    }

    #[test]
    fn a_draw_lands_on_no_pin_kept_the_nand_pin_or_the_retired_one() {
        let settings =
            Settings { nand_pin: Pin::parse("135791"), retired_pin: Pin::parse("112233"), ..Settings::default() };
        let state = lit(&settings);
        state.page_pin(at(&state, 1), spelling(482_913)).unwrap();
        state.page_pin(at(&state, 31), spelling(246_802)).unwrap();
        let offers = offering([112_233, 135_791, 482_913, 246_802, 975_310]);
        let drawn = state.page_pin(at(&state, 61), offers).unwrap().map(|shown| shown.pin);
        assert_eq!(drawn, Pin::parse("975310"));
    }

    #[test]
    fn pins_drawn_stay_bounded_whatever_the_console_presses() {
        let state = lit(&Settings::default());
        for n in 0..100 {
            state.sign_out_all();
            state.page_pin(at(&state, 1), spelling(100_000 + n)).unwrap();
        }
        assert_eq!(state.pins.drawn.locked().page.len(), usize::try_from(KEPT_PINS).unwrap());
    }

    #[test]
    fn a_pin_set_by_hand_stays_expired_whatever_is_drawn() {
        let state = lit(&Settings { retired_pin: Pin::parse("482913"), ..Settings::default() });
        assert_eq!(state.typed_page_pin("482913", at(&state, 1)), Typed::Expired);
        state.page_pin(at(&state, 1), offering([482_913, 246_802])).unwrap();
        assert_eq!(state.typed_page_pin("482913", at(&state, 2)), Typed::Expired);
        assert_eq!(state.typed_page_pin("246802", at(&state, 2)), Typed::Taken);
    }

    #[test]
    fn dark_screens_draw_no_pin_and_keep_the_newest() {
        let state = State::new(Settings::default());
        assert_eq!(state.page_pin(at(&state, 1), spelling(482_913)).unwrap(), None);
        assert_eq!(state.typed_page_pin("482913", at(&state, 1)), Typed::Wrong);
        state.show_screens(true);
        let shown = state.page_pin(at(&state, 1), spelling(482_913)).unwrap().unwrap();
        state.show_screens(false);
        let dark = state.page_pin(at(&state, 95), spelling(135_790)).unwrap().unwrap();
        assert_eq!((dark.pin, dark.left), (shown.pin, Duration::from_secs(25)));
        assert_eq!(state.typed_page_pin("135790", at(&state, 95)), Typed::Wrong);
    }

    #[test]
    fn signing_every_browser_out_makes_the_pins_shown_expired() {
        let state = lit(&Settings::default());
        let before = state.page_pin(at(&state, 1), spelling(111_111)).unwrap().unwrap();
        let shown = state.page_pin(at(&state, 31), spelling(246_801)).unwrap().unwrap();
        state.sign_out_all();
        for pin in [before.pin, shown.pin] {
            assert_eq!(state.typed_page_pin(pin.as_str(), at(&state, 32)), Typed::Expired);
        }
        // The same window draws again.
        let next = state.page_pin(at(&state, 32), spelling(135_790)).unwrap().unwrap();
        assert_ne!(next.pin, shown.pin);
        assert_eq!(state.typed_page_pin(next.pin.as_str(), at(&state, 33)), Typed::Taken);
        assert_eq!(state.typed_page_pin(shown.pin.as_str(), at(&state, 33)), Typed::Expired);
        assert_eq!(state.page_pin(at(&state, 59), spelling(9)).unwrap().unwrap().pin, next.pin);
    }
}
