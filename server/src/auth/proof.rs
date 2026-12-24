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

/// What `typed` opens up to `reach`, `program` its sender.
pub(super) fn by_pin(
    runtime: &Runtime,
    settings: &Settings,
    typed: &str,
    reach: Realm,
    program: Option<IpAddr>,
) -> Opened {
    let typed_as = |realm| runtime.state.typed_pin(realm, typed, Instant::now());
    let page = if settings.is_pin_enabled { typed_as(Realm::Normal) } else { Typed::Wrong };
    let has_nand = reach == Realm::Nand && settings.has_nand_access();
    // A program's own PIN outlives its turn, there alone.
    let is_kept = || has_nand && program.is_some_and(|ip| runtime.state.is_program(ip, typed));
    match (page, typed_as(Realm::Nand)) {
        (Typed::Taken, _) => Opened::Into(Realm::Normal),
        (_, Typed::Taken) if has_nand => Opened::Into(Realm::Nand),
        _ if is_kept() => Opened::Kept,
        (Typed::Expired, _) => Opened::Expired(Realm::Normal),
        // Past a pause, nothing tells of a PIN in use.
        (_, Typed::Expired) if reach == Realm::Nand || !runtime.state.is_in_use(typed) => Opened::Expired(Realm::Nand),
        _ => Opened::Wrong,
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
