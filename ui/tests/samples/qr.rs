//! The QR code screen's samples.

use ui::model::{Bottom, BottomScreen, CodeTimer, Key, QrCode, Tab, Top, TopScreen};

use super::{hints, home_top, own};

/// With a PIN on: a ticket in the address.
const LINK: &str = "http://192.168.1.168/?ticket=9f3a7c1e5b2d48a6c0e1f7b39d4a2c85";
/// The same on another port, which makes a larger code.
const LINK_ON_PORT: &str = "http://192.168.1.168:8080/?ticket=9f3a7c1e5b2d48a6c0e1f7b39d4a2c85";
/// Without a PIN the code is the plain address.
const PLAIN: &str = "http://192.168.1.168/";

fn screen(link: &str) -> BottomScreen {
    let body = Bottom::Qr(QrCode { link: own(link) });
    BottomScreen { tab: Tab::Home, body, prompt: None, flow: None, held: None }
}

/// The top screen with the seconds left; none leaves Home.
fn top(seconds: Option<u64>) -> TopScreen {
    let home = TopScreen { hints: hints(&[(&[Key::B], "Back")]), has_tabs: false, ..home_top() };
    match seconds {
        Some(seconds) => TopScreen { body: Top::Code(CodeTimer { seconds }), ..home },
        None => home,
    }
}

pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("qr", top(Some(161))), ("qr-ending", top(Some(10))), ("qr-full", top(Some(900))), ("qr-plain", top(None))]
}

pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![("qr", screen(LINK)), ("qr-port", screen(LINK_ON_PORT)), ("qr-plain", screen(PLAIN))]
}
