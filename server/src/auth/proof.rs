//! What a typed PIN or password opens now.

use std::net::IpAddr;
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
    /// NAND, by the PIN its program signed in with before.
    Kept,
    /// `realm`'s PIN of the minutes before.
    Expired(Realm),
    Wrong,
}

impl Opened {
    pub(super) fn realm(self) -> Option<Realm> {
        match self {
            Opened::Into(realm) => Some(realm),
            Opened::Kept => Some(Realm::Nand),
            Opened::Expired(_) | Opened::Wrong => None,
        }
    }

    /// Whether it counts as a wrong PIN for `asked`.
    pub(super) fn is_guess(self, asked: Realm) -> bool {
        match self {
            Opened::Into(_) | Opened::Kept => false,
            // An expired page PIN is still a guess at NAND's.
            Opened::Expired(realm) => realm < asked,
            Opened::Wrong => true,
        }
    }
}

/// Where a PIN came from, and how.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sender {
    pub ip: IpAddr,
    /// By HTTP Basic, as a program sends one PIN on.
    pub is_basic: bool,
}

/// What `typed` from `sender` opens up to `reach`.
pub(super) fn by_pin(runtime: &Runtime, settings: &Settings, typed: &str, reach: Realm, sender: Sender) -> Opened {
    let typed_as = |realm| runtime.state.typed_pin(realm, typed, Instant::now());
    let page = if settings.is_pin_enabled { typed_as(Realm::Normal) } else { Typed::Wrong };
    let has_nand = reach == Realm::Nand && settings.has_nand_access();
    // A program sends its own PIN with whatever it asks.
    let is_kept = || settings.has_nand_access() && sender.is_basic && runtime.state.is_program(sender.ip, typed);
    match (page, typed_as(Realm::Nand)) {
        (Typed::Taken, _) => Opened::Into(Realm::Normal),
        // The first to open takes it: another finds it expired.
        (_, Typed::Taken) if has_nand && runtime.state.claim_nand_pin(typed, sender.ip) => Opened::Into(Realm::Nand),
        _ if is_kept() => Opened::Kept,
        (Typed::Expired, _) => Opened::Expired(Realm::Normal),
        (_, Typed::Taken | Typed::Expired) if reach == Realm::Nand => Opened::Expired(Realm::Nand),
        // Past a pause, nothing tells of a PIN in use.
        (_, Typed::Expired) if !runtime.state.is_in_use(typed) => Opened::Expired(Realm::Nand),
        _ => Opened::Wrong,
    }
}

/// What a program's password, no PIN, opens: the app password.
pub(super) fn by_app_password(settings: &Settings, password: &str) -> Opened {
    let is_app = settings.apps_password().is_some_and(|known| known.matches(password));
    if is_app { Opened::Into(Realm::Normal) } else { Opened::Wrong }
}

/// The widest realm `ip`'s cookie opens, or PIN off does.
pub(super) fn proven(runtime: &Runtime, settings: &Settings, request: &Request, ip: IpAddr) -> Option<Realm> {
    let is_session = |realm, token: &str| runtime.state.is_session(realm, ip, token);
    let has_session = |realm: Realm| {
        realm.is_guarded(settings) && cookie(request, realm).is_some_and(|token| is_session(realm, token))
    };
    if has_session(Realm::Nand) {
        Some(Realm::Nand)
    } else if !settings.is_pin_enabled || has_session(Realm::Normal) {
        Some(Realm::Normal)
    } else {
        None
    }
}
