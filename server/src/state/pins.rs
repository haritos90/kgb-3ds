//! The PINs that turn: six random digits each half-minute window.

use std::io;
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
}

impl Pins {
    /// The PIN of `window`, drawn when first asked for.
    fn pin(
        &self,
        realm: Realm,
        window: u64,
        retired: impl Iterator<Item = Pin>,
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
        let taken: Vec<Pin> = drawer.kept().map(|old| old.pin).chain(retired).collect();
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

    fn now(&self, window: u64) -> u64 {
        self.drawn.locked().current(window)
    }

    /// What `typed` is in `window`, timed alike whatever matches.
    fn typed(&self, realm: Realm, window: u64, typed: &str, retired: RetiredPins) -> Typed {
        let drawer = self.drawn.locked();
        let window = drawer.current(window);
        // Bits, not booleans: no match ends a fold early.
        let retired = retired.iter().fold(0_u8, |found, pin| found | u8::from(pin.matches(typed)));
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
        let retired = settings.retired_pin.into_iter().chain(nand.iter());
        let pin = self.pins.pin(realm, window(self.started, now), retired, random)?;
        Ok(Some(ShownPin { pin, left }))
    }

    /// What `typed` is as `realm`'s PIN at `now`.
    pub(crate) fn typed_pin(&self, realm: Realm, typed: &str, now: Instant) -> Typed {
        let retired = match realm {
            Realm::Normal => RetiredPins::first_of(self.settings().retired_pin),
            Realm::Nand => self.retired_nand_pins(),
        };
        self.pins.typed(realm, window(self.started, now), typed, retired)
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

    /// What `typed` is as a page PIN at `now`.
    fn as_page(state: &State, typed: &str, now: Instant) -> Typed {
        state.typed_pin(Realm::Normal, typed, now)
    }

    /// What `typed` is as a NAND PIN `seconds` in.
    fn as_nand(state: &State, typed: &str, seconds: u64) -> Typed {
        state.typed_pin(Realm::Nand, typed, at(state, seconds))
    }

    /// Both PINs on, beside one set by hand.
    fn both() -> Settings {
        Settings { is_debug: true, is_nand_on: true, retired_pin: Pin::parse("112233"), ..Settings::default() }
    }

    /// Lit, with `both` and a retired NAND PIN.
    fn lit_with_retired() -> Arc<State> {
        let state = lit(&both());
        state.recall_nand_pins(RetiredPins::first_of(Pin::parse("864209")));
        state
    }

    /// The digits of a draw that must succeed.
    fn digits(drawn: io::Result<Option<ShownPin>>) -> String {
        drawn.unwrap().map_or_default(|shown| shown.pin.to_string())
    }

    #[test]
    fn a_pin_is_taken_in_two_windows_and_expired_for_ten_more() {
        let state = lit(&Settings::default());
        let shown = state.page_pin(at(&state, 29), spelling(482_913)).unwrap().unwrap();
        assert_eq!((shown.pin.as_str(), shown.left), ("482913", Duration::from_secs(1)));
        let typed = |seconds| as_page(&state, "482913", at(&state, seconds));
        assert_eq!([typed(0), typed(29), typed(30), typed(59)], [Typed::Taken; 4]);
        assert_eq!([typed(60), typed(150), typed(359)], [Typed::Expired; 3]);
        assert_eq!([typed(360), typed(3600)], [Typed::Wrong; 2]);
        assert_eq!(as_page(&state, "482914", at(&state, 10)), Typed::Wrong);
        assert_eq!(as_page(&state, "48291", at(&state, 10)), Typed::Wrong);
    }

    #[test]
    fn each_window_draws_once_and_never_repeats_the_one_before() {
        let state = lit(&Settings::default());
        let first = state.page_pin(at(&state, 1), spelling(5)).unwrap().unwrap();
        // The same window answers the same PIN, whatever the draw.
        assert_eq!(state.page_pin(at(&state, 29), spelling(6)).unwrap().unwrap().pin, first.pin);
        let second = state.page_pin(at(&state, 30), offering([5, 8])).unwrap().unwrap();
        assert_eq!((first.pin.as_str(), second.pin.as_str()), ("000005", "000008"));
        assert_eq!(second.left, PIN_TURN);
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
        assert_eq!(as_page(&state, "111111", at(&state, 2)), Typed::Expired);
        assert_eq!(as_page(&state, "222222", at(&state, 2)), Typed::Taken);
        assert_eq!(as_page(&state, "222222", at(&state, 95)), Typed::Taken);
        assert_eq!(as_page(&state, "222222", at(&state, 120)), Typed::Expired);
    }

    #[test]
    fn twelve_pins_are_kept_and_none_while_pin_is_off() {
        let state = lit(&Settings::default());
        for n in 0..20u32 {
            state.page_pin(at(&state, u64::from(n) * 30), spelling(100 + n)).unwrap();
        }
        assert_eq!(state.pins.drawn.locked().page.len() as u64, KEPT_PINS);
        let now = at(&state, 19 * 30);
        assert_eq!(as_page(&state, "000119", now), Typed::Taken);
        assert_eq!(as_page(&state, "000118", now), Typed::Taken);
        assert_eq!(as_page(&state, "000117", now), Typed::Expired);
        assert_eq!(as_page(&state, "000107", now), Typed::Wrong);
        state.edit_settings(|settings| settings.is_pin_enabled = false);
        assert_eq!(state.page_pin(now, spelling(1)).unwrap(), None);
        assert_eq!(as_page(&state, "000119", now), Typed::Wrong, "turning PIN off forgets them");
    }

    /// A draw offering `numbers` in turn.
    fn offering<const N: usize>(numbers: [u32; N]) -> impl FnMut(&mut [u8]) -> io::Result<()> {
        let mut offers = numbers.into_iter();
        move |bytes| spelling(offers.next().unwrap_or_default())(bytes)
    }

    #[test]
    fn a_draw_for_either_realm_lands_on_no_pin_kept_or_retired_for_any() {
        let state = lit_with_retired();
        assert_eq!(digits(state.page_pin(at(&state, 1), spelling(482_913))), "482913");
        assert_eq!(digits(state.nand_pin(at(&state, 1), offering([112_233, 864_209, 482_913, 135_791]))), "135791");
        // Eleven windows on, both are expired and still kept.
        let late = at(&state, 11 * 30);
        assert_eq!(digits(state.page_pin(late, offering([112_233, 864_209, 135_791, 482_913, 246_802]))), "246802");
        assert_eq!(digits(state.nand_pin(late, offering([246_802, 112_233, 135_791, 482_913, 975_310]))), "975310");
    }

    #[test]
    fn a_nand_pin_turns_with_the_page_pin_and_expires_as_it_does() {
        let state = lit(&both());
        let page = state.page_pin(at(&state, 29), spelling(482_913)).unwrap().unwrap();
        let shown = state.nand_pin(at(&state, 29), spelling(135_791)).unwrap().unwrap();
        assert_eq!((shown.pin.as_str(), shown.left), ("135791", page.left));
        assert_eq!([0, 29, 30, 59].map(|seconds| as_nand(&state, "135791", seconds)), [Typed::Taken; 4]);
        assert_eq!([60, 150, 359].map(|seconds| as_nand(&state, "135791", seconds)), [Typed::Expired; 3]);
        assert_eq!([360, 3600].map(|seconds| as_nand(&state, "135791", seconds)), [Typed::Wrong; 2]);
        // Neither PIN is the other realm's.
        assert_eq!(as_page(&state, "135791", at(&state, 29)), Typed::Wrong);
        assert_eq!([as_nand(&state, "482913", 29), as_nand(&state, "112233", 29)], [Typed::Wrong; 2]);
        assert_eq!(digits(state.nand_pin(at(&state, 30), spelling(975_310))), "975310");
        assert_eq!([as_nand(&state, "135791", 59), as_nand(&state, "975310", 59)], [Typed::Taken; 2]);
    }

    #[test]
    fn a_retired_nand_pin_is_expired_as_the_nand_pin_alone() {
        let state = lit_with_retired();
        assert_eq!([0, 360, 3600].map(|seconds| as_nand(&state, "864209", seconds)), [Typed::Expired; 3]);
        assert_eq!(as_page(&state, "864209", at(&state, 1)), Typed::Wrong);
    }

    #[test]
    fn a_nand_pin_is_drawn_only_on_lit_screens_with_nand_access() {
        let state = State::new(both());
        assert_eq!(state.nand_pin(at(&state, 1), spelling(135_791)).unwrap(), None);
        state.show_screens(true);
        // The page PIN's switch leaves it alone.
        state.edit_settings(|settings| settings.is_pin_enabled = false);
        assert_eq!(digits(state.nand_pin(at(&state, 1), spelling(135_791))), "135791");
        state.show_screens(false);
        assert_eq!(digits(state.nand_pin(at(&state, 95), spelling(975_310))), "135791");
        assert_eq!(as_nand(&state, "975310", 95), Typed::Wrong, "drawn in the dark");
        state.show_screens(true);
        state.edit_settings(|settings| settings.is_nand_on = false);
        assert_eq!(state.nand_pin(at(&state, 96), spelling(975_310)).unwrap(), None);
    }

    #[test]
    fn nand_pins_shown_before_nand_access_or_the_pin_moved_are_expired() {
        let state = lit(&both());
        assert_eq!(digits(state.nand_pin(at(&state, 1), spelling(135_791))), "135791");
        state.edit_settings(|settings| settings.is_debug = false);
        assert_eq!(as_nand(&state, "135791", 2), Typed::Expired);
        state.edit_settings(|settings| (settings.is_debug, settings.is_nand_on) = (true, true));
        assert_eq!(as_nand(&state, "135791", 2), Typed::Expired);
        // The same window draws again; other settings spend nothing.
        assert_eq!(digits(state.nand_pin(at(&state, 2), offering([135_791, 975_310]))), "975310");
        state.edit_settings(|settings| settings.port = 8080);
        assert_eq!(as_nand(&state, "975310", 3), Typed::Taken);
        for (is_on, next) in [(false, 246_802), (true, 135_792)] {
            state.edit_settings(|settings| settings.is_pin_enabled = is_on);
            assert_eq!(as_nand(&state, "975310", 3), Typed::Expired);
            assert_eq!(digits(state.nand_pin(at(&state, 3), offering([975_310, next]))), next.to_string());
        }
    }

    #[test]
    fn a_failing_source_draws_no_nand_pin() {
        let state = lit(&both());
        assert!(state.nand_pin(at(&state, 1), |_| Err(io::ErrorKind::Unsupported.into())).is_err());
        assert_eq!(as_nand(&state, "000000", 1), Typed::Wrong);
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
        assert_eq!(as_page(&state, "482913", at(&state, 1)), Typed::Expired);
        state.page_pin(at(&state, 1), offering([482_913, 246_802])).unwrap();
        assert_eq!(as_page(&state, "482913", at(&state, 2)), Typed::Expired);
        assert_eq!(as_page(&state, "246802", at(&state, 2)), Typed::Taken);
    }

    #[test]
    fn dark_screens_draw_no_pin_and_keep_the_newest() {
        let state = State::new(Settings::default());
        assert_eq!(state.page_pin(at(&state, 1), spelling(482_913)).unwrap(), None);
        assert_eq!(as_page(&state, "482913", at(&state, 1)), Typed::Wrong);
        state.show_screens(true);
        let shown = state.page_pin(at(&state, 1), spelling(482_913)).unwrap().unwrap();
        state.show_screens(false);
        let dark = state.page_pin(at(&state, 95), spelling(135_790)).unwrap().unwrap();
        assert_eq!((dark.pin, dark.left), (shown.pin, Duration::from_secs(25)));
        assert_eq!(as_page(&state, "135790", at(&state, 95)), Typed::Wrong);
    }

    #[test]
    fn signing_every_browser_out_makes_the_pins_shown_expired() {
        let state = lit(&Settings::default());
        let before = state.page_pin(at(&state, 1), spelling(111_111)).unwrap().unwrap();
        let shown = state.page_pin(at(&state, 31), spelling(246_801)).unwrap().unwrap();
        state.sign_out_all();
        for pin in [before.pin, shown.pin] {
            assert_eq!(as_page(&state, pin.as_str(), at(&state, 32)), Typed::Expired);
        }
        // The same window draws again.
        let next = state.page_pin(at(&state, 32), spelling(135_790)).unwrap().unwrap();
        assert_ne!(next.pin, shown.pin);
        assert_eq!(as_page(&state, next.pin.as_str(), at(&state, 33)), Typed::Taken);
        assert_eq!(as_page(&state, shown.pin.as_str(), at(&state, 33)), Typed::Expired);
        assert_eq!(state.page_pin(at(&state, 59), spelling(9)).unwrap().unwrap().pin, next.pin);
    }

    #[test]
    fn signing_every_browser_out_makes_the_nand_pins_shown_expired() {
        let state = lit(&both());
        assert_eq!(digits(state.nand_pin(at(&state, 1), spelling(135_791))), "135791");
        state.sign_out_all();
        assert_eq!(as_nand(&state, "135791", 2), Typed::Expired);
        assert_eq!(digits(state.nand_pin(at(&state, 2), offering([135_791, 975_310]))), "975310");
    }
}
