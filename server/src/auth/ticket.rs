//! Signing in with the ticket a link carries.

use std::net::IpAddr;

use super::{By, LINK_PATH, admit, see_other, start_session};
use crate::bytes::ip_text;
use crate::ctx::Runtime;
use crate::failure::Result;
use crate::http::Reply;
use crate::state::{Era, Note, Realm, Refused};

/// A good ticket in `era` signs in, locks or not.
pub(super) fn sign_in(runtime: &Runtime, ip: IpAddr, code: &str, era: Era) -> Result<Reply<'static>> {
    let settings = runtime.state.settings();
    // Without a PIN there is nothing to sign in to.
    if !Realm::Normal.is_guarded(&settings) {
        return Ok(see_other(LINK_PATH, None));
    }
    // Locks guard guessable PINs, not 128-bit tickets.
    if !runtime.state.spend_link_ticket(era, code) {
        runtime.state.log_refusal(Refused::Link, ip, || Note::auth_link_refused(&ip_text(ip)));
        return Err(Realm::Normal.refusal());
    }
    // Drawn on the console and spent once, it proves.
    admit(runtime, ip, Realm::Normal, &settings, era, By::Person);
    Ok(see_other(LINK_PATH, start_session(runtime, ip, Realm::Normal, &settings, era)?))
}
