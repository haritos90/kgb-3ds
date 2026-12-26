//! One request: parse, authorise, dispatch, render errors.

use std::borrow::Cow;

use crate::auth::{SignIn, authorize, challenge, is_navigation, retry_after, sign_in};
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::http::media::{HTML_TYPE, JSON_MEDIA, TEXT_TYPE};
use crate::http::{Connection, JSON_HEADERS, Method, Reply, Request, Status};
use crate::json::Object;
use crate::period::KEYBOARD_RETRY;
use crate::routes::{self, Access, Area, Found, Guard, Run};
use crate::state::{Note, Realm, Refused};
use crate::storage::in_nand;
use crate::web::Notice;
use crate::{api, dav, origin, paths, vfs, web};

/// What a connection does after a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Request,
    Close,
}

/// A request's path, decoded once.
struct Target<'a> {
    /// As sent, percent-decoded.
    decoded: Cow<'a, str>,
    /// Decoded and tidied; none when the path is invalid.
    path: Option<String>,
}

impl<'a> Target<'a> {
    fn of(request: &'a Request) -> Target<'a> {
        let decoded = request.decoded_path();
        let path = decoded.as_deref().and_then(paths::normalize);
        Target { decoded: decoded.unwrap_or(Cow::Borrowed(request.path())), path }
    }

    fn path(&self) -> Result<&str> {
        self.path.as_deref().ok_or_else(|| Failure::InvalidPath.into())
    }

    /// The decoded path, its leading slashes cut to one.
    fn api_path(&self) -> &str {
        let bare = self.decoded.trim_start_matches('/');
        let slashes = self.decoded.len() - bare.len();
        &self.decoded[slashes.saturating_sub(1)..]
    }

    fn area(&self) -> Area {
        if self.api_path().starts_with(api::PREFIX) { Area::Api } else { Area::Files }
    }

    /// What routes match: an API name, else the path.
    fn endpoint(&self, area: Area) -> &str {
        match area {
            Area::Api => self.api_path().strip_prefix(api::PREFIX).unwrap_or_default(),
            Area::Files => self.path.as_deref().unwrap_or_default(),
        }
    }

    /// The realm `request` reaches, by the paths its handler reads.
    fn realm(&self, area: Area, request: &Request) -> Realm {
        let inside = |path: Option<String>| path.is_some_and(|path| in_nand(&path).is_some());
        let reaches_nand = match area {
            Area::Api => inside(request.query("path").and_then(|raw| paths::normalize(&raw))),
            Area::Files => {
                self.path.as_deref().is_some_and(|path| in_nand(path).is_some())
                    || inside(dav::destination(request).ok())
            }
        };
        if reaches_nand { Realm::Nand } else { Realm::Normal }
    }
}

/// How an error reaches the client.
enum Form {
    Json,
    /// The PIN page, for a browser that must sign in.
    Page,
    Text,
}

/// Reads one request and answers it; `let_in` hears it passed.
pub(crate) fn answer(runtime: &Runtime, connection: &mut Connection, let_in: &dyn Fn()) -> Next {
    let request = match connection.request() {
        Ok(request) => request,
        Err(fault) => {
            connection.closes = true;
            let _ = connection.send(Reply::refusal(fault.clone()).text(fault.line(runtime.state.settings().language)));
            return Next::Close;
        }
    };
    // It came to a kept connection, which closes unanswered.
    if runtime.is_stopped() {
        return Next::Close;
    }
    let target = Target::of(&request);
    let area = target.area();
    let realm = target.realm(area, &request);
    // Read before judging: a move since ends what this reads.
    let in_era = (realm == Realm::Nand).then(|| runtime.within(runtime.state.era()));
    let runtime = in_era.as_ref().unwrap_or(runtime);
    let debug = runtime.state.settings().is_debug;
    let found = routes::find(area, target.endpoint(area), request.method, debug);
    let login = if area == Area::Files { SignIn::of_page(&request) } else { None };
    let (mut asked, mut is_let_in) = (Realm::Normal, false);
    let replied = origin::admit(&request, area == Area::Files && login.is_none()).and_then(|()| match &login {
        Some(way) => sign_in(runtime, &request, connection, way, &mut asked),
        None if found.access() != Access::Pin => dispatch(runtime, &request, connection, &target, found),
        None => authorize(runtime, &request, connection, realm).and_then(|()| {
            is_let_in = true;
            let_in();
            dispatch(runtime, &request, connection, &target, found)
        }),
    });
    let sent = replied.and_then(|reply| {
        let refused = reply.fault().cloned();
        connection.send(reply).map(|()| refused)
    });
    let (fault, is_answered) = match sent {
        Ok(None) => return next(connection),
        Ok(Some(refused)) => (refused, true),
        Err(fault) => (fault, false),
    };
    let (cut_short, is_gone) = (!is_answered && connection.has_responded, fault.failure == Failure::ConnectionClosed);
    if !is_answered && !cut_short && !is_gone {
        let pin_asked = login.as_ref().filter(|way| way.is_pin()).map(|_| asked);
        let refused = refusal(runtime, &request, connection, &fault, area, pin_asked);
        let allow = (fault.failure == Failure::MethodNotAllowed)
            .then(|| ("Allow", routes::allowed(area, target.endpoint(area), debug)));
        let _ = connection.send(refused.with(allow));
    }
    let status = Status::from(fault.failure);
    let is_read = matches!(request.method, Method::Get | Method::Head | Method::Propfind);
    // WebDAV clients try methods; readers try paths.
    let probe =
        (status == Status::NOT_FOUND && is_read) || (fault.failure == Failure::MethodNotAllowed && area != Area::Api);
    // Cancelled jobs and refused PINs log their own end.
    let is_refused_pin = status == Status::UNAUTHORIZED || fault.failure == Failure::TooManyTries;
    // A page turned away from the screens keeps asking.
    let is_turned_away = fault.failure == Failure::RemoteBusy;
    // So does an upload the system keyboard holds back.
    let is_told = fault.failure == Failure::KeyboardOpen && !runtime.state.is_first_refusal();
    // Anyone may send these: a few a window.
    let log = |note: Note| {
        if is_let_in {
            runtime.state.log(note);
        } else {
            runtime.state.log_refusal(Refused::Request, connection.peer, || note);
        }
    };
    if is_gone {
        log(Note::client_left(request.method_name(), &target.decoded));
    } else if !is_refused_pin && !is_turned_away && !is_told && !fault.is_paused() && !fault.is_cancelled() && !probe {
        log(Note::request_failed(request.method_name(), &target.decoded, fault));
    }
    if cut_short || is_gone { Next::Close } else { next(connection) }
}

/// Another request follows a whole reply and body.
fn next(connection: &Connection) -> Next {
    if connection.closes || !connection.is_body_done() { Next::Close } else { Next::Request }
}

/// Runs the route `found` names, after its guard.
fn dispatch<'a>(
    runtime: &'a Runtime,
    request: &'a Request,
    connection: &mut Connection,
    target: &'a Target,
    found: Found<'a>,
) -> Result<Reply<'a>> {
    runtime.state.seen(connection.peer);
    let area = target.area();
    let path = if area == Area::Api { None } else { Some(target.path()?) };
    let (route, rest) = match found {
        Found::Route(route, rest) => (route, rest),
        Found::Refused => return Err(Failure::MethodNotAllowed.into()),
        Found::Unknown => return Err(Failure::UnknownEndpoint.into()),
    };
    let argument = path.unwrap_or(rest);
    match route.guard {
        Guard::Change => vfs::refuse_change(runtime, argument)?,
        Guard::Copy => vfs::refuse_copy(runtime, argument)?,
        Guard::Nothing => {}
    }
    let _writing = route.writes.then(|| runtime.state.admit_writing()).transpose()?;
    match route.run {
        Run::Handler(handler) => handler(runtime, request, connection, argument),
        Run::Options => Ok(dav::options(routes::allowed(area, argument, runtime.state.settings().is_debug))),
    }
}

/// An error as JSON, the PIN page or text.
fn refusal(
    runtime: &Runtime,
    request: &Request,
    connection: &Connection,
    fault: &Fault,
    area: Area,
    pin_asked: Option<Realm>,
) -> Reply<'static> {
    let status = Status::from(fault.failure);
    let is_locked = fault.failure == Failure::TooManyTries;
    let form = if area != Area::Files || request.accepts(JSON_MEDIA) {
        Form::Json
    } else if (status == Status::UNAUTHORIZED || is_locked)
        && runtime.state.settings().has_web_page
        && is_navigation(request)
    {
        Form::Page
    } else {
        Form::Text
    };
    let refused = Reply::refusal(fault.clone());
    let reply = match form {
        Form::Json => refused.with(JSON_HEADERS),
        Form::Page => refused
            .header("Content-Type", HTML_TYPE)
            .header("Cache-Control", "no-store")
            .header(web::POLICY_HEADER, web::login_policy()),
        Form::Text => refused.header("Content-Type", TEXT_TYPE),
    };
    let asked = (status == Status::UNAUTHORIZED && !matches!(form, Form::Page)).then(|| challenge(request, fault));
    let retry = match fault.failure {
        Failure::TooManyTries => retry_after(runtime, connection.peer),
        Failure::KeyboardOpen => Some(KEYBOARD_RETRY.as_secs().to_string()),
        _ => None,
    };
    let retry = retry.map(|seconds| ("Retry-After", seconds));
    let reply = reply.with(web::GUARD_HEADERS).with(asked).with(retry);
    let settings = runtime.state.settings();
    let notice = if is_locked {
        Notice::Held(fault.failure.message(settings.language))
    } else if fault.failure == Failure::PinExpired {
        Notice::Expired
    } else if pin_asked.is_some() {
        Notice::WrongPin
    } else {
        Notice::Nothing
    };
    match form {
        Form::Json => reply.text(fault.json(Object::new(), settings.language).end()),
        Form::Page => {
            // A held sign-in keeps the page it was typed on.
            let realm = pin_asked.filter(|_| is_locked).unwrap_or(Realm::asked_by(fault));
            reply.text(web::login(realm, notice, settings.language, settings.web_theme))
        }
        Form::Text => reply.text(fault.line(settings.language)),
    }
}
