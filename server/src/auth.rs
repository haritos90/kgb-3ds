//! Who may ask: PINs, their cookies, the app password.

use std::net::IpAddr;

use lang::{Label, Language};

use crate::bytes::ip_text;
use crate::config::{Pin, Settings};
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, NAND_PIN_FIELD, Result};
use crate::http::media::{FORM_TYPE, HTML_MEDIA};
use crate::http::{Connection, Method, Reply, Request, Status};
use crate::paths;
use crate::state::{Era, LINK_TICKET_QUERY, Note, Proven, Realm, Refused, Struck};
use proof::{Opened, Sender};

pub(crate) mod base64;
mod proof;
mod ticket;

/// Marks the web page's requests; it asks for PINs itself.
const PAGE_HEADER: &str = "x-requested-with";
/// The challenge for the web page; browsers show no prompt.
const PAGE_CHALLENGE: &str = "X-WWW-Authenticate";
const CHALLENGE: &str = "WWW-Authenticate";
/// What every session cookie carries after its value.
const COOKIE_ATTRIBUTES: &str = "Path=/; HttpOnly; SameSite=Strict";
/// More than a PIN form ever holds.
const MAX_FORM_BYTES: usize = 256;
/// The fields a browser signs in with, by realm.
const PIN_FIELD: &str = "pin";
/// The page a link opens and returns to.
const LINK_PATH: &str = "/";
/// The session cookies, by realm.
const COOKIE: &str = crate::ID;
const NAND_COOKIE: &str = concat!(lang::app_id!(), "_nand");

impl Realm {
    fn cookie(self) -> &'static str {
        match self {
            Realm::Normal => COOKIE,
            Realm::Nand => NAND_COOKIE,
        }
    }

    /// The field a browser signs in with.
    pub(crate) fn field(self) -> &'static str {
        match self {
            Realm::Normal => PIN_FIELD,
            Realm::Nand => NAND_PIN_FIELD,
        }
    }

    /// The realm's words appear in a client's sign-in prompt.
    fn challenge(self) -> String {
        match self {
            Realm::Normal => format!("Basic realm=\"{}: {}\"", crate::NAME, Language::DEFAULT.text(Label::SignInRealm)),
            Realm::Nand => format!("Basic realm=\"{} NAND\"", crate::NAME),
        }
    }

    /// Whether a PIN guards it, neither open nor closed.
    pub(crate) fn is_guarded(self, settings: &Settings) -> bool {
        match self {
            Realm::Normal => settings.is_pin_enabled,
            Realm::Nand => settings.has_nand_access(),
        }
    }

    /// The realm whose PIN a refusal asks for.
    pub(crate) fn asked_by(fault: &Fault) -> Realm {
        if fault.asks_nand_pin() { Realm::Nand } else { Realm::Normal }
    }

    fn refusal(self) -> Fault {
        match self {
            Realm::Normal => Failure::Unauthorized.into(),
            Realm::Nand => Fault::from(Failure::NandPinNeeded),
        }
    }
}

/// Who showed a right PIN or ticket.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// The page's form, or a ticket the console drew.
    Person,
    /// Sent by any program, as often as it likes.
    Program,
}

/// A PIN typed for a realm.
#[derive(Debug)]
struct Typed {
    realm: Realm,
    pin: String,
}

/// How a browser signed in, and so its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SignIn {
    /// A link's ticket; it goes on to the plain address.
    Ticket(String),
    /// A form posted to a page; it goes there.
    Form,
    /// The page's script posted it; no page follows.
    Script,
}

impl SignIn {
    /// The sign-in a request for a page carries, if any.
    pub(crate) fn of_page(request: &Request) -> Option<SignIn> {
        if is_form(request) {
            return Some(SignIn::Form);
        }
        // Only a browser opening the link spends its ticket.
        let is_link = request.method == Method::Get && request.path() == LINK_PATH;
        request.query(LINK_TICKET_QUERY).filter(|_| is_link).map(|code| SignIn::Ticket(code.into_owned()))
    }

    /// Whether a PIN was typed, rather than a ticket opened.
    pub(crate) fn is_pin(&self) -> bool {
        !matches!(self, SignIn::Ticket(_))
    }
}

/// A form posted by a browser.
fn is_form(request: &Request) -> bool {
    request.method == Method::Post && request.header("content-type").is_some_and(|kind| kind.starts_with(FORM_TYPE))
}

/// The PIN in a posted form, the NAND PIN first.
fn typed_in_form(connection: &mut Connection) -> Result<Option<Typed>> {
    let body = connection.body_text(MAX_FORM_BYTES + 1)?;
    if body.len() > MAX_FORM_BYTES {
        return Err(Failure::InvalidRequest.into());
    }
    let fields: Vec<(&str, &str)> = body.split('&').filter_map(|field| field.split_once('=')).collect();
    let typed = |realm: Realm| fields.iter().find(|(name, _)| *name == realm.field()).map(|(_, pin)| (realm, *pin));
    // Typed as Home spells it: "482 913".
    let digits = |pin: &str| paths::decode(pin, true).unwrap_or_default().replace(' ', "");
    Ok(Realm::ALL.into_iter().find_map(typed).map(|(realm, pin)| Typed { realm, pin: digits(pin) }))
}

/// A browser opening a page or posting a form.
pub(crate) fn is_navigation(request: &Request) -> bool {
    (matches!(request.method, Method::Get | Method::Head) || is_form(request)) && request.accepts(HTML_MEDIA)
}

/// The value of `realm`'s cookie in `request`.
fn cookie(request: &Request, realm: Realm) -> Option<&str> {
    let pairs = request.header("cookie").into_iter().flat_map(|value| value.split(';'));
    pairs
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == realm.cookie()).then_some(value))
}

/// Whether the page's header came, which other sites cannot send.
pub(crate) fn has_page_header(request: &Request) -> bool {
    request.header(PAGE_HEADER).is_some()
}

/// The web page's requests: it asks for PINs itself.
fn is_from_page(request: &Request) -> bool {
    has_page_header(request) || Realm::ALL.into_iter().any(|realm| cookie(request, realm).is_some())
}

/// The header naming the PIN a refused client must send.
pub(crate) fn challenge(request: &Request, fault: &Fault) -> (&'static str, String) {
    let name = if is_from_page(request) { PAGE_CHALLENGE } else { CHALLENGE };
    (name, Realm::asked_by(fault).challenge())
}

/// The password of an HTTP Basic `Authorization`.
fn password(request: &Request) -> Option<String> {
    let (scheme, data) = request.header("authorization")?.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let text = String::from_utf8(base64::decode(data)?).ok()?;
    text.split_once(':').map(|(_, password)| password.to_string())
}

/// Whether `ip`'s cookie opens NAND; no password is read.
pub(crate) fn opens_nand(runtime: &Runtime, request: &Request, ip: IpAddr) -> bool {
    proof::proven(runtime, &runtime.state.settings(), request, ip) == Some(Realm::Nand)
}

/// Signs in by PIN or ticket; `asked` gets the realm.
#[optimize(size)]
pub(crate) fn sign_in<'a>(
    runtime: &Runtime,
    request: &'a Request,
    connection: &mut Connection,
    way: &SignIn,
    asked: &mut Realm,
) -> Result<Reply<'a>> {
    // Read once: a move while judging admits and opens nothing.
    let era = runtime.state.era();
    let typed = match way {
        SignIn::Ticket(code) => return ticket::sign_in(runtime, connection.peer, code, era),
        SignIn::Form | SignIn::Script => typed_in_form(connection)?.ok_or_else(|| Realm::Normal.refusal())?,
    };
    let (settings, peer) = (runtime.state.settings(), connection.peer);
    *asked = typed.realm;
    let asked = typed.realm;
    // Nothing guarded: any PIN signs in, and none counts.
    let is_open = asked == Realm::Normal && !Realm::ALL.into_iter().any(|realm| realm.is_guarded(&settings));
    let (opened, struck) = read(runtime, peer, asked, &typed.pin, |reach| {
        let opened = proof::by_pin(runtime, &settings, &typed.pin, reach, Sender { ip: peer, is_basic: false });
        (opened, !is_open && opened.is_guess(asked))
    })?;
    // The typed PIN alone decides: a cookie excuses no guess.
    let realm = match opened {
        Opened::Into(realm) if realm >= asked => {
            // Any program may post the script's sign-in, unbounded.
            let by = if *way == SignIn::Form { By::Person } else { By::Program };
            admit(runtime, peer, realm, &settings, era, by);
            realm
        }
        _ if is_open => Realm::Normal,
        Opened::Into(_) | Opened::Kept => return Err(asked.refusal()),
        Opened::Expired(realm) if realm >= asked => return Err(expired(runtime, peer, asked, &typed.pin)),
        Opened::Expired(_) | Opened::Wrong => return Err(reject(runtime, peer, asked, struck)),
    };
    let cookie = start_session(runtime, peer, realm, &settings, era)?;
    if *way == SignIn::Script {
        return Ok(Reply::new(Status::NO_CONTENT).header("Cache-Control", "no-store").with(cookie));
    }
    // A second slash or a scheme would leave this server.
    let path = Some(request.path()).filter(|path| path.starts_with('/') && !path[1..].starts_with(['/', '\\']));
    Ok(see_other(path.unwrap_or("/"), cookie))
}

/// Sends the browser on, signed in if a cookie began.
fn see_other<'a>(location: &'a str, cookie: Option<(&'static str, String)>) -> Reply<'a> {
    Reply::new(Status::SEE_OTHER).header("Cache-Control", "no-store").header("Location", location).with(cookie)
}

/// Starts `ip`'s session under `era`: its cookie, if guarded.
fn start_session(
    runtime: &Runtime,
    ip: IpAddr,
    realm: Realm,
    settings: &Settings,
    era: Era,
) -> Result<Option<(&'static str, String)>> {
    if !realm.is_guarded(settings) {
        return Ok(None);
    }
    let token = runtime.state.open_session(realm, ip, era, |bytes| runtime.system.secret(bytes))?;
    Ok(Some(("Set-Cookie", format!("{}={token}; {COOKIE_ATTRIBUTES}", realm.cookie()))))
}

/// Signs in with the PIN the page's script posts.
pub(crate) fn sign_in_script<'a>(
    runtime: &'a Runtime,
    request: &'a Request,
    connection: &mut Connection,
    _: &'a str,
) -> Result<Reply<'a>> {
    sign_in(runtime, request, connection, &SignIn::Script, &mut Realm::Normal)
}

/// Ends the sessions `request` holds and clears their cookies.
#[expect(clippy::unnecessary_wraps, reason = "every route handler shares one signature")]
pub(crate) fn sign_out(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    Realm::ALL
        .into_iter()
        .for_each(|realm| cookie(request, realm).into_iter().for_each(|token| runtime.state.end_session(realm, token)));
    let cleared =
        Realm::ALL.map(|realm| ("Set-Cookie", format!("{}=; Max-Age=0; {COOKIE_ATTRIBUTES}", realm.cookie())));
    Ok(Reply::new(Status::NO_CONTENT).with(cleared))
}

/// Lets `request` into `needed`, or refuses it.
pub(crate) fn authorize(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    needed: Realm,
) -> Result<()> {
    // Read before judging, as a sign-in reads it.
    let era = runtime.state.era();
    let (settings, peer) = (runtime.state.settings(), connection.peer);
    if needed == Realm::Nand && !Realm::Nand.is_guarded(&settings) {
        // Closed NAND answers as a missing folder does.
        authorize(runtime, request, connection, Realm::Normal)?;
        return Err(Failure::NotFound.into());
    }
    // Enough by its cookie, a request's password is never read.
    let by_cookie = proof::proven(runtime, &settings, request, peer);
    if by_cookie.is_some_and(|realm| realm >= needed) {
        return Ok(());
    }
    let password = password(request);
    // Only passwords shaped as a PIN wait and count.
    let pin = password.as_deref().and_then(Pin::parse);
    let mut is_new_program = false;
    let (opened, struck) = match (password.as_deref(), pin) {
        (Some(typed), Some(pin)) => {
            let (opened, struck) = read(runtime, peer, needed, typed, |reach| {
                let opened = proof::by_pin(runtime, &settings, typed, reach, Sender { ip: peer, is_basic: true });
                // Kept while judged: the PIN may turn right after.
                if opened == Opened::Into(Realm::Nand) {
                    is_new_program = runtime.state.keep_program(peer, pin, era);
                }
                (opened, opened.is_guess(asked(by_cookie.max(opened.realm()), needed)))
            })?;
            (Some(opened), struck)
        }
        (typed, _) => (typed.map(|typed| proof::by_app_password(&settings, typed)), None),
    };
    if is_new_program {
        runtime.state.log(Note::auth_nand_app(&ip_text(peer)));
    }
    // Only a right PIN proves; the app password never does.
    match opened.zip(pin) {
        Some((Opened::Into(realm), _)) => admit(runtime, peer, realm, &settings, era, By::Program),
        // Proving again would double a guesser's tries beside it.
        Some((Opened::Kept, _)) => runtime.state.throttle().keep_proof(peer, runtime.state.now()),
        Some((Opened::Expired(Realm::Nand), pin)) => runtime.state.hear_expired(pin),
        _ => {}
    }
    let proven = by_cookie.max(opened.and_then(Opened::realm));
    if proven.is_some_and(|realm| realm >= needed) {
        return Ok(());
    }
    let asked = asked(proven, needed);
    Err(match (password.as_deref(), opened) {
        // Its sender knew of NAND: name the PIN it needs.
        (Some(typed), Some(Opened::Expired(realm))) if realm >= asked => {
            expired(runtime, peer, realm.min(needed), typed)
        }
        (Some(_), Some(Opened::Expired(_) | Opened::Wrong)) if pin.is_some() => reject(runtime, peer, asked, struck),
        (Some(_), Some(Opened::Wrong)) => wrong_password(runtime, peer, asked),
        _ => asked.refusal(),
    })
}

/// The realm a refusal asks for, given what was proven.
fn asked(proven: Option<Realm>, needed: Realm) -> Realm {
    // Behind the normal PIN, NAND stays unnamed until signed in.
    if proven.is_some() { needed } else { Realm::Normal }
}

/// Judges `pin` for `needed` unless held, counting it if wrong.
fn read<T>(
    runtime: &Runtime,
    ip: IpAddr,
    needed: Realm,
    pin: &str,
    judge: impl FnOnce(Realm) -> (T, bool),
) -> Result<(T, Option<Struck>)> {
    let now = runtime.state.now();
    let window = runtime.state.pin_window(now);
    let judged = runtime.state.throttle().read(ip, needed, pin, window, now, judge);
    judged.ok_or_else(|| Failure::TooManyTries.into())
}

/// Seconds `ip` must wait, for a `Retry-After` header.
pub(crate) fn retry_after(runtime: &Runtime, ip: IpAddr) -> Option<String> {
    // Which realm was refused is unknown here: the longer wait.
    let (throttle, now) = (runtime.state.throttle(), runtime.state.now());
    let wait = Realm::ALL.into_iter().filter_map(|realm| throttle.wait(ip, realm, now)).max();
    wait.map(|left| u64::try_from(left.as_millis().div_ceil(1000)).unwrap_or(u64::MAX).to_string())
}

/// Notes the proof; a person's widest forgets the address's failures.
#[inline(never)]
#[optimize(size)]
fn admit(runtime: &Runtime, ip: IpAddr, realm: Realm, settings: &Settings, era: Era, by: By) {
    let is_widest = realm == Realm::Nand || !settings.has_nand_access();
    let shown = Proven { realm, is_widest, forgives: by == By::Person && is_widest };
    runtime.state.admit(ip, shown, era);
}

/// Answers a PIN of the minutes before: logged once.
fn expired(runtime: &Runtime, ip: IpAddr, asked: Realm, typed: &str) -> Fault {
    if runtime.state.throttle().is_new_expired(ip, typed, runtime.state.now()) {
        runtime.state.log_refusal(Refused::Expired, ip, || Note::auth_expired(&ip_text(ip)));
    }
    // The detail names the field to send again.
    Fault { failure: Failure::PinExpired, detail: (asked == Realm::Nand).then(|| NAND_PIN_FIELD.to_string()) }
}

/// Answers a password no PIN: logged once a window.
fn wrong_password(runtime: &Runtime, ip: IpAddr, realm: Realm) -> Fault {
    runtime.state.log_refusal(Refused::Password, ip, || Note::auth_wrong_password(&ip_text(ip)));
    realm.refusal()
}

/// Logs a wrong PIN counted, and refuses it.
fn reject(runtime: &Runtime, ip: IpAddr, realm: Realm, struck: Option<Struck>) -> Fault {
    if let Some(struck) = struck {
        let address = ip_text(ip);
        runtime.state.log(Note::auth_failed(&address, u64::from(struck.failures)));
        if struck.is_first_lock {
            runtime.state.log(Note::auth_locked(&address));
        }
        if struck.is_first_pause {
            runtime.state.log(Note::auth_slowed());
        }
    }
    realm.refusal()
}

#[cfg(test)]
mod tests;
