//! The page PIN, new every 30 seconds, on Home.

use ui::lang::Label;
use ui::model::{BottomScreen, PinClock, Status, Tone, Top, TopScreen, WebAccess};

use super::{home, home_top, log, own, status};

/// Seconds a PIN shows before the next.
const PERIOD: u8 = 30;
/// A made-up PIN of the moment.
const PIN: &str = "482913";

/// Home with the PIN and `left` seconds of it.
fn home_with(left: u8) -> TopScreen {
    let mut screen = home_top();
    if let Top::Home(home) = &mut screen.body {
        home.pin = Some(own(PIN));
        home.clock = Some(PinClock { left, period: PERIOD });
    }
    screen
}

/// A PIN typed a minute late, then a wrong one.
fn expired() -> TopScreen {
    let mut screen = home_with(22);
    if let Top::Home(home) = &mut screen.body {
        let lines: [log::Row; 7] = [
            ("14:30:01", Label::LogListening, &["80"], Tone::Plain),
            ("14:30:01", Label::LogSignInHint, &[], Tone::Plain),
            ("14:30:01", Label::LogAppPasswordHint, &[], Tone::Plain),
            ("14:31:12", Label::LogDeviceConnected, &["Desk-Laptop 192.168.1.20"], Tone::Plain),
            ("14:32:05", Label::LogDeviceConnected, &["192.168.1.31"], Tone::Plain),
            ("14:32:40", Label::LogAuthExpired, &["192.168.1.31"], Tone::Warn),
            ("14:32:51", Label::LogAuthFailed, &["192.168.1.31", "1"], Tone::Warn),
        ];
        home.log = log::lines(&lines).into();
    }
    screen
}

/// The first start after the update: other apps are told.
fn updated() -> TopScreen {
    let mut screen = home_with(27);
    if let Top::Home(home) = &mut screen.body {
        let lines: [log::Row; 4] = [
            ("14:30:01", Label::LogAppsNeedPassword, &[], Tone::Plain),
            ("14:30:01", Label::LogAppUpdated, &["0.34.6", "0.35.0"], Tone::Good),
            ("14:30:02", Label::LogListening, &["80"], Tone::Plain),
            ("14:30:02", Label::LogSignInHint, &[], Tone::Plain),
        ];
        home.log = log::lines(&lines).into();
    }
    screen
}

/// The bar of a page open to the whole network.
pub(super) fn open(status: Status) -> Status {
    Status { web: WebAccess::Open, ..status }
}

/// PIN off: Home's card says so, the bar warns.
fn pin_off() -> TopScreen {
    let mut screen = home_top();
    screen.status = open(screen.status);
    if let Top::Home(home) = &mut screen.body {
        (home.pin, home.clock) = (None, None);
    }
    screen
}

/// PIN on but no digits: none drawn, or no randomness.
fn unknown() -> TopScreen {
    let mut screen = home_top();
    if let Top::Home(home) = &mut screen.body {
        (home.pin, home.clock) = (Some(own("--")), None);
    }
    screen
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("pin-home-full", home_with(PERIOD)),
        ("pin-home-ending", home_with(4)),
        ("pin-home-expired", expired()),
        ("pin-home-updated", updated()),
        ("pin-home-off", pin_off()),
        ("pin-home-unknown", unknown()),
        (
            "pin-home-off-nand",
            TopScreen { status: Status { is_debug: true, has_nand_access: true, ..open(status()) }, ..pin_off() },
        ),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let names = [
        "pin-home-full",
        "pin-home-ending",
        "pin-home-expired",
        "pin-home-updated",
        "pin-home-off",
        "pin-home-unknown",
        "pin-home-off-nand",
    ];
    names.map(|name| (name, home::bottom())).into()
}
