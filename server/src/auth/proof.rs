//! What a typed PIN or password opens now.

use std::time::Instant;

use super::cookie;
use crate::config::Settings;
use crate::ctx::Runtime;
use crate::http::Request;
use crate::state::{Realm, Typed};

/// What a typed PIN or password opens now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Opened {
    Into(Realm),
    /// A page PIN of the minutes before: no guess.
    Expired,
    Wrong,
}

impl Opened {
    pub(super) fn realm(self) -> Option<Realm> {
        match self {
            Opened::Into(realm) => Some(realm),
            Opened::Expired | Opened::Wrong => None,
        }
    }

    /// Whether it counts as a wrong PIN for `asked`.
    pub(super) fn is_guess(self, asked: Realm) -> bool {
        // An expired page PIN guesses nothing at the page PIN.
        self == Opened::Wrong || (self == Opened::Expired && asked == Realm::Nand)
    }
}

/// What `typed` opens as a PIN, up to `reach`.
pub(super) fn by_pin(runtime: &Runtime, settings: &Settings, typed: &str, reach: Realm) -> Opened {
    let page = if settings.is_pin_enabled { runtime.state.typed_page_pin(typed, Instant::now()) } else { Typed::Wrong };
    let is_nand = reach == Realm::Nand && settings.nand_access_pin().is_some_and(|nand| nand.matches(typed));
    match (page, is_nand) {
        // A NAND PIN shown as page PIN opens no NAND.
        (Typed::Taken, _) => Opened::Into(Realm::Normal),
        (_, true) => Opened::Into(Realm::Nand),
        (Typed::Expired, false) => Opened::Expired,
        (Typed::Wrong, false) => Opened::Wrong,
    }
}

/// What a program's password, no PIN, opens: the app password.
pub(super) fn by_app_password(settings: &Settings, password: &str) -> Opened {
    let is_app = settings.apps_password().is_some_and(|known| known.matches(password));
    if is_app { Opened::Into(Realm::Normal) } else { Opened::Wrong }
}

/// The widest realm `request`'s cookie opens, or PIN off does.
pub(super) fn proven(runtime: &Runtime, settings: &Settings, request: &Request) -> Option<Realm> {
    let has_session = |realm: Realm| {
        realm.is_guarded(settings) && cookie(request, realm).is_some_and(|token| runtime.state.is_session(realm, token))
    };
    if has_session(Realm::Nand) {
        Some(Realm::Nand)
    } else if !settings.is_pin_enabled || has_session(Realm::Normal) {
        Some(Realm::Normal)
    } else {
        None
    }
}
