//! Sign-in helpers for the loopback tests.

use std::fmt::Write as _;
use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use server::period::{PIN_FIRST_LOCK, PIN_TURN};
use server::state::State;

use super::{Fixture, Response};

/// The page PIN a fixture shows while PIN is on.
pub const PAGE_PIN: &str = "123456";
/// The NAND PIN a fixture shows, NAND access on.
pub const NAND_PIN: &str = "246810";
/// Where both show: ahead of any test's clock.
pub const PIN_WINDOW: u32 = 10;

/// Moves the clock of sign-ins and pictures on by `time`.
pub fn pass(fixture: &Fixture, time: Duration) {
    fixture.state.hold_clock(Some(fixture.state.now() + time));
}

/// Guesses until this address is locked for `LONG_LOCK` seconds.
pub fn lock_for_long(fixture: &Fixture, guess: impl Fn() -> Response) {
    (0..6).for_each(|_| assert_eq!(guess().status, 401));
    for doubled in 0..7 {
        pass(fixture, PIN_FIRST_LOCK * (1 << doubled));
        assert_eq!(guess().status, 401);
    }
}

/// The seventh doubling, past what `at_once` lets a wait take.
pub const LONG_LOCK: &str = "256";

/// The middle of `window`, counted from the server's start.
pub(super) fn in_window(state: &State, window: u32) -> Instant {
    state.started() + PIN_TURN * window + PIN_TURN / 2
}

/// Draws `shown` for `PIN_WINDOW` while PIN is on.
pub(super) fn show_pin(state: &State, shown: &str) {
    // Home draws a PIN only on lit screens.
    if state.settings().is_pin_enabled {
        state.show_screens(true);
    }
    let drawn = state.page_pin(in_window(state, PIN_WINDOW), spelling(shown));
    assert!(drawn.unwrap().is_none_or(|drawn| drawn.pin.as_str() == shown));
}

/// Draws `shown` for `window` while NAND access is on.
pub fn show_nand_pin(state: &State, window: u32, shown: &str) {
    if state.settings().has_nand_access() {
        state.show_screens(true);
    }
    let drawn = state.nand_pin(in_window(state, window), spelling(shown));
    assert!(drawn.unwrap().is_none_or(|drawn| drawn.pin.as_str() == shown));
}

/// A draw that spells `pin`.
fn spelling(pin: &str) -> impl FnMut(&mut [u8]) -> io::Result<()> {
    let number: u32 = pin.parse().unwrap();
    move |bytes| {
        bytes.fill(0);
        bytes[..4].copy_from_slice(&number.to_be_bytes());
        Ok(())
    }
}

/// A wrong PIN that no earlier call returned.
pub fn wrong_pin() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("9{:05}", NEXT.fetch_add(1, Ordering::Relaxed) % 100_000)
}

/// The session cookie holding `value`.
pub fn session_cookie(value: &str) -> String {
    format!("{}={value}", server::ID)
}

/// The NAND session cookie holding `value`.
pub fn nand_cookie(value: &str) -> String {
    format!("{}_nand={value}", server::ID)
}

/// What a refused client shows beside its fields.
pub fn realm() -> String {
    format!("Basic realm=\"{}: app password as password, any user name\"", server::NAME)
}

/// What a client refused for the NAND PIN shows.
pub fn nand_realm() -> String {
    format!("Basic realm=\"{} NAND\"", server::NAME)
}

/// A Basic `Authorization` value with a fresh wrong PIN.
pub fn wrong_basic() -> String {
    format!("Basic {}", base64(format!("x:{}", wrong_pin()).as_bytes()))
}

/// `bytes` in base64, spelt here a second time.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bits = bytes.iter().fold(String::new(), |mut bits, byte| {
        write!(bits, "{byte:08b}").unwrap();
        bits
    });
    let padded = format!("{bits}{}", "0".repeat((6 - bits.len() % 6) % 6));
    let digits =
        (0..padded.len() / 6).map(|at| ALPHABET[usize::from_str_radix(&padded[at * 6..at * 6 + 6], 2).unwrap()]);
    let text: String = digits.map(char::from).collect();
    format!("{text}{}", "=".repeat((4 - text.len() % 4) % 4))
}
