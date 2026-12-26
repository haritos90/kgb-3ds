//! Every route: methods, paths, what it needs, its handler.

use crate::api::remote;
use crate::api::{backups, debug, files, play_later, status, store, titles, undo, web_theme};
use crate::ctx::Runtime;
use crate::failure::Result;
use crate::http::{Connection, Method, Reply, Request};
use crate::{auth, dav, install};

/// Answers a request; the `&str` is its path or argument.
pub(crate) type Handler = for<'a> fn(&'a Runtime, &'a Request, &mut Connection, &'a str) -> Result<Reply<'a>>;

/// Where a request's path leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Area {
    /// `/:api/` and a name.
    Api,
    /// The storages.
    Files,
}

/// The paths a route answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pattern {
    /// This API name alone.
    Name(&'static str),
    /// This API name, then the handler's argument.
    Prefix(&'static str),
    /// Every path of the area.
    Any(Area),
}

impl Pattern {
    fn area(self) -> Area {
        match self {
            Pattern::Name(_) | Pattern::Prefix(_) => Area::Api,
            Pattern::Any(area) => area,
        }
    }

    /// What follows the name, when `endpoint` of `area` matches.
    fn rest(self, area: Area, endpoint: &str) -> Option<&str> {
        if self.area() != area {
            return None;
        }
        match self {
            Pattern::Name(name) => (endpoint == name).then_some(""),
            Pattern::Prefix(name) => endpoint.strip_prefix(name),
            Pattern::Any(_) => Some(endpoint),
        }
    }
}

/// What a request proves before its route runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// Nothing: answered before any PIN.
    Open,
    /// It carries a PIN and signs in.
    SignIn,
    /// The PIN of the realm its paths reach.
    Pin,
}

/// What a route refuses before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Guard {
    Nothing,
    /// Changes to NAND, the game card or kept files.
    Change,
    /// Copies of NAND, kept files or settings.
    Copy,
}

/// How a route answers.
#[derive(Clone, Copy)]
pub(crate) enum Run {
    Handler(Handler),
    /// Names the methods the path takes.
    Options,
}

#[derive(Clone, Copy)]
pub(crate) struct Route {
    pub(crate) methods: &'static [Method],
    pub(crate) pattern: Pattern,
    pub(crate) access: Access,
    pub(crate) guard: Guard,
    /// On only when the settings file says `debug=on`.
    pub(crate) is_debug: bool,
    /// Refused under the system keyboard, which lets the console sleep.
    pub(crate) writes: bool,
    pub(crate) run: Run,
}

impl Route {
    const fn new(methods: &'static [Method], pattern: Pattern, run: Run) -> Route {
        Route { methods, pattern, access: Access::Pin, guard: Guard::Nothing, is_debug: false, writes: false, run }
    }

    const fn api(name: &'static str, methods: &'static [Method], handler: Handler) -> Route {
        Route::new(methods, Pattern::Name(name), Run::Handler(handler))
    }

    const fn files(methods: &'static [Method], guard: Guard, run: Run) -> Route {
        Route { guard, ..Route::new(methods, Pattern::Any(Area::Files), run) }
    }

    const fn debug(self) -> Route {
        Route { is_debug: true, ..self }
    }

    const fn writing(self) -> Route {
        Route { writes: true, ..self }
    }

    const fn with(self, access: Access) -> Route {
        Route { access, ..self }
    }
}

const GET: &[Method] = &[Method::Get];
const POST: &[Method] = &[Method::Post];
const READ: &[Method] = &[Method::Get, Method::Head];
/// An upload's held bytes: told, gone on from, dropped.
const PART: &[Method] = &[Method::Get, Method::Post, Method::Delete];

/// Every route; `Allow` lists an area's methods in this order.
pub(crate) const ROUTES: &[Route] = &[
    Route::api("info", GET, status::info),
    Route::api("types", GET, status::types),
    Route::api("ls", GET, files::list),
    Route::api("tree", GET, files::tree),
    Route::api("transfers", GET, status::transfers),
    Route::api("recent", GET, status::recent),
    Route::api("downloads", GET, status::downloads),
    Route::api("titles", &[Method::Get, Method::Post], titles::list),
    Route::api("store/homebrew", GET, store::homebrew),
    Route::api("store/games", GET, store::games),
    Route::api("play_later", POST, play_later::add),
    Route::api("play_later", &[Method::Delete], play_later::remove),
    Route::api("log", GET, status::log),
    Route::api("hash", GET, files::hash),
    Route::api("debug/zeros", GET, debug::zeros).debug(),
    Route::api("debug/null", &[Method::Put], debug::null).debug().writing(),
    Route::api("debug/tune", &[Method::Get, Method::Post], debug::tune).debug(),
    Route::api("debug/card", POST, debug::card).debug().writing(),
    Route::api("debug/internet", POST, debug::internet).debug(),
    Route::api("debug/speed", GET, debug::page).debug(),
    Route::api("cancel", POST, status::cancel),
    Route::api("launch", POST, titles::launch),
    Route::api("backup", POST, titles::back_up).writing(),
    Route::api("backups", GET, backups::list),
    Route::api("backups/zip", GET, backups::zip),
    Route::api("reboot", POST, titles::reboot),
    Route::api("poweroff", POST, titles::power_off),
    Route::api("web_theme", POST, web_theme::change),
    Route::api("screens", POST, status::screens),
    Route::api("remote/frame", GET, remote::frame),
    Route::api("remote/frame", &[Method::Delete], remote::leave),
    Route::api("remote/input", POST, remote::input),
    Route::api("when_done", POST, status::when_done),
    Route::api("undo", GET, undo::list),
    Route::api("undo/restore", POST, undo::restore).writing(),
    Route::api("undo/forget", POST, undo::forget).writing(),
    Route::api("part", PART, files::part),
    Route::api("install", POST, install::http::post).writing(),
    Route::api("extract", POST, files::extract).writing(),
    Route::new(&[Method::Put], Pattern::Prefix("install/"), Run::Handler(install::http::put)).writing(),
    Route::new(PART, Pattern::Prefix("install/"), Run::Handler(install::http::part)),
    Route::new(&[Method::Delete], Pattern::Prefix("titles/"), Run::Handler(titles::remove)).writing(),
    Route::api("session", POST, auth::sign_in_script).with(Access::SignIn),
    Route::api("session/end", POST, auth::sign_out).with(Access::Open),
    Route::files(&[Method::Options], Guard::Nothing, Run::Options),
    Route::files(READ, Guard::Nothing, Run::Handler(dav::get)),
    Route::files(&[Method::Put], Guard::Change, Run::Handler(dav::store)).writing(),
    Route::files(&[Method::Delete], Guard::Change, Run::Handler(dav::delete)).writing(),
    Route::files(&[Method::Mkcol], Guard::Change, Run::Handler(dav::make_dir)).writing(),
    Route::files(&[Method::Move], Guard::Change, Run::Handler(dav::transfer)).writing(),
    Route::files(&[Method::Copy], Guard::Copy, Run::Handler(dav::transfer)).writing(),
    Route::files(&[Method::Propfind], Guard::Nothing, Run::Handler(dav::propfind)),
    Route::files(&[Method::Proppatch], Guard::Change, Run::Handler(dav::proppatch)),
    Route::files(&[Method::Lock], Guard::Change, Run::Handler(dav::lock)).writing(),
    Route::files(&[Method::Unlock], Guard::Nothing, Run::Handler(dav::unlock)),
];

/// What the table holds for a request.
#[derive(Clone, Copy)]
pub(crate) enum Found<'p> {
    /// The route, and what follows its name.
    Route(&'static Route, &'p str),
    /// The path takes other methods.
    Refused,
    /// No route answers the path.
    Unknown,
}

impl Found<'_> {
    /// What the request must prove; a refusal needs the PIN.
    pub(crate) fn access(self) -> Access {
        match self {
            Found::Route(route, _) => route.access,
            Found::Refused | Found::Unknown => Access::Pin,
        }
    }
}

/// The routes at `endpoint` of `area`, with their arguments.
fn at(area: Area, endpoint: &str, is_debug: bool) -> impl Iterator<Item = (&'static Route, &str)> {
    let open = ROUTES.iter().filter(move |route| is_debug || !route.is_debug);
    open.filter_map(move |route| Some((route, route.pattern.rest(area, endpoint)?)))
}

/// The route for `method` at `endpoint` of `area`.
pub(crate) fn find(area: Area, endpoint: &str, method: Method, is_debug: bool) -> Found<'_> {
    let mut known = at(area, endpoint, is_debug).peekable();
    if known.peek().is_none() {
        return Found::Unknown;
    }
    known
        .find(|(route, _)| route.methods.contains(&method))
        .map_or(Found::Refused, |(route, rest)| Found::Route(route, rest))
}

/// The methods `endpoint` takes, as `Allow` lists them.
pub(crate) fn allowed(area: Area, endpoint: &str, is_debug: bool) -> String {
    let running = at(area, endpoint, is_debug);
    let names: Vec<&str> = running.flat_map(|(route, _)| route.methods.iter().map(|method| method.as_str())).collect();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The methods that write, remove, move or lock a path.
    const CHANGES: [Method; 6] =
        [Method::Put, Method::Delete, Method::Mkcol, Method::Move, Method::Proppatch, Method::Lock];

    #[test]
    fn every_change_to_the_storages_is_guarded() {
        for route in ROUTES.iter().filter(|route| route.pattern == Pattern::Any(Area::Files)) {
            let expected = match route.methods {
                [Method::Copy] => Guard::Copy,
                [method] if CHANGES.contains(method) => Guard::Change,
                _ => Guard::Nothing,
            };
            assert_eq!(route.guard, expected, "{:?}", route.methods);
        }
        assert!(
            ROUTES
                .iter()
                .filter(|route| route.guard != Guard::Nothing)
                .all(|route| route.pattern.area() == Area::Files)
        );
    }

    #[test]
    fn what_writes_is_named_and_so_is_every_other_change() {
        let changing = ROUTES.iter().filter(|route| {
            let reads = [Method::Get, Method::Head, Method::Options, Method::Propfind];
            route.methods.iter().any(|method| !reads.contains(method))
        });
        let (writing, others): (Vec<&Route>, Vec<&Route>) = changing.partition(|route| route.writes);
        let named = |routes: &[&Route]| -> Vec<String> {
            let name = |route: &&Route| match route.pattern {
                Pattern::Name(name) | Pattern::Prefix(name) => name.to_string(),
                Pattern::Any(_) => route.methods.iter().map(|method| method.as_str()).collect(),
            };
            routes.iter().map(name).collect()
        };
        let files = ["PUT", "DELETE", "MKCOL", "MOVE", "COPY", "LOCK"];
        let api = [
            "debug/null",
            "debug/card",
            "backup",
            "undo/restore",
            "undo/forget",
            "install",
            "extract",
            "install/",
            "titles/",
        ];
        assert_eq!(named(&writing), [api.as_slice(), &files].concat());
        // Small notes, orders, and what ends or reads.
        let small =
            ["titles", "play_later", "play_later", "debug/tune", "debug/internet", "cancel", "launch", "reboot"];
        let rest =
            ["poweroff", "web_theme", "screens", "remote/frame", "remote/input", "when_done", "part", "install/"];
        let last = ["session", "session/end", "PROPPATCH", "UNLOCK"];
        assert_eq!(named(&others), [small.as_slice(), &rest, &last].concat());
        assert!(ROUTES.iter().filter(|route| route.writes).all(|route| route.access == Access::Pin));
    }

    #[test]
    fn only_signing_in_and_out_go_without_the_pin() {
        let unguarded: Vec<(Pattern, Access)> = ROUTES
            .iter()
            .filter(|route| route.access != Access::Pin)
            .map(|route| (route.pattern, route.access))
            .collect();
        let expected = [(Pattern::Name("session"), Access::SignIn), (Pattern::Name("session/end"), Access::Open)];
        assert_eq!(unguarded, expected);
        assert!(ROUTES.iter().filter(|route| route.access != Access::Pin).all(|route| route.methods == POST));
    }

    #[test]
    fn debug_routes_are_named_so_and_hidden_while_off() {
        for route in ROUTES {
            let is_named = matches!(route.pattern, Pattern::Name(name) if name.starts_with("debug/"));
            assert_eq!(route.is_debug, is_named, "{:?}", route.pattern);
        }
        assert!(matches!(find(Area::Api, "debug/tune", Method::Get, false), Found::Unknown));
        assert!(matches!(find(Area::Api, "debug/tune", Method::Get, true), Found::Route(..)));
    }

    #[test]
    fn a_path_takes_each_method_once() {
        for (at, route) in ROUTES.iter().enumerate() {
            let twice = ROUTES[at + 1..].iter().filter(|other| other.pattern == route.pattern);
            let shared = twice.flat_map(|other| other.methods).find(|method| route.methods.contains(method));
            assert_eq!(shared, None, "{:?}", route.pattern);
        }
    }

    #[test]
    fn routes_are_found_by_name_area_and_method() {
        assert!(matches!(find(Area::Api, "titles/0004", Method::Delete, false), Found::Route(_, "0004")));
        assert!(matches!(find(Area::Api, "titles", Method::Delete, false), Found::Refused));
        assert!(matches!(find(Area::Api, "nothing", Method::Get, false), Found::Unknown));
        assert!(matches!(find(Area::Files, "/a", Method::Other, false), Found::Refused));
        assert!(matches!(find(Area::Api, "install/a.cia", Method::Put, false), Found::Route(_, "a.cia")));
        assert!(matches!(find(Area::Api, "install", Method::Post, false), Found::Route(_, "")));
        assert!(matches!(find(Area::Api, "install/a.cia", Method::Post, false), Found::Route(_, "a.cia")));
        assert!(matches!(find(Area::Api, "install/a.cia", Method::Move, false), Found::Refused));
    }

    #[test]
    fn allow_lists_the_methods_that_run() {
        let files = "OPTIONS, GET, HEAD, PUT, DELETE, MKCOL, MOVE, COPY, PROPFIND, PROPPATCH, LOCK, UNLOCK";
        assert_eq!(allowed(Area::Files, "/a", false), files);
        assert_eq!(
            (allowed(Area::Api, "part", false).as_str(), allowed(Area::Api, "debug/tune", true).as_str()),
            ("GET, POST, DELETE", "GET, POST")
        );
        assert_eq!(allowed(Area::Api, "install/a.cia", false), "PUT, GET, POST, DELETE");
    }
}
