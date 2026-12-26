//! The programs' socket calls, and the locks around them.

mod fields;

use std::collections::HashSet;

use crate::reach::{Files, Reach, lock_name};
use crate::scan::{
    calls, find_function_body, functions, locked_parts, mask_worker_closures, name_before, strip_comments_and_strings,
    words, worker_closures,
};
use crate::source::{Source, sources};
use crate::{INLINE_COMBINATORS, WAIT_PATTERNS, hits, is_main_ui_file, main_ui_code};
use fields::Fields;

/// Socket calls by names that nothing else has.
const SOCKET_PATTERNS: &[&str] = &[
    ".accept(",
    ".readable(",
    ".recv_from(",
    ".send_to(",
    ".set_nonblocking(",
    ".shutdown(",
    ".tune(",
    ".writable(",
    "TcpListener::bind(",
    "TcpStream::connect(",
    "UdpSocket::bind(",
    "drop(listener)",
    "drop(stream)",
    "libc::connect(",
    "libc::poll(",
];

/// Socket calls only where the file names a socket.
const STREAM_PATTERNS: &[&str] = &[".flush(", ".peek(", ".read(", ".read_exact(", ".write(", ".write_all("];

/// What closes the sockets a field holds, by dropping them.
const DROPS: &[&str] = &[".clear(", ".drain(", ".retain(", ".truncate(", " = None"];

/// Requests to the console's services by other names.
const SERVICE_PATTERNS: &[&str] = &[".generate_random_bytes(", ".random(", ".secret(", "svcSendSyncRequest("];

/// How a thread's end is awaited.
const EXIT_PATTERNS: &[&str] = &["exited.wait("];

/// The types that are sockets.
const SOCKETS: [&str; 3] = ["TcpListener", "TcpStream", "UdpSocket"];

/// Holds its lock over socket calls; its threads may wait.
const CLOSING: &str = "server/src/net/closing.rs";

/// `code` without what it starts on other threads.
fn own_code(code: &str) -> String {
    mask_worker_closures(code, INLINE_COMBINATORS)
}

/// `files` without what they start on other threads.
fn own(files: &Files) -> Files {
    files.iter().map(|(path, code)| (path.clone(), own_code(code))).collect()
}

/// Both programs' code; the stand-in console is in neither.
fn programs() -> Files {
    let is_shipped = |source: &&Source| {
        ["app/src/", "server/src/"].iter().any(|program| source.path.starts_with(program))
            && !source.path.starts_with("server/src/host/")
            && !source.is_test()
    };
    let stripped = |source: &Source| (source.path.clone(), strip_comments_and_strings(source.shipped()));
    sources().iter().filter(is_shipped).map(stripped).collect()
}

/// The app's code that runs on the screen thread.
fn screen() -> Files {
    let code = |source: &Source| (source.path.clone(), main_ui_code(source));
    sources().iter().filter(|source| is_main_ui_file(source)).map(code).collect()
}

/// Finds the socket calls in the code of `Files`.
struct Finder<'a> {
    /// Files that name a socket.
    streams: HashSet<&'a str>,
    fields: Fields<'a>,
}

impl<'a> Finder<'a> {
    fn new(files: &'a Files) -> Finder<'a> {
        let is_stream = |code: &str| words(code).any(|word| SOCKETS.contains(&word));
        let streams = files.iter().filter(|(_, code)| is_stream(code)).map(|(path, _)| &**path);
        Finder { streams: streams.collect(), fields: Fields::new(files) }
    }

    /// The calls and closes that `code` at `path` makes itself.
    fn calls(&self, path: &str, code: &str) -> Vec<String> {
        let streams = if self.streams.contains(path) { STREAM_PATTERNS } else { &[] };
        let called = [SOCKET_PATTERNS, streams].into_iter().flat_map(|patterns| hits(code, patterns));
        let drops = DROPS.iter().flat_map(|drop| code.match_indices(drop));
        let closes =
            drops.map(|(at, drop)| (name_before(code, at), drop)).filter(|(name, _)| self.fields.is_socket(path, name));
        called.map(|(_, call)| call).chain(closes.map(|(name, drop)| format!("{name}{drop}"))).collect()
    }
}

/// A lock held over socket calls.
#[derive(Debug)]
struct Held {
    path: String,
    /// The function that holds it.
    holder: String,
    lock: String,
    calls: Vec<String>,
}

/// Every lock that `files` hold over what `slow` finds.
fn held_over(files: &Files, slow: impl Fn(&str, &str) -> Vec<String>) -> Vec<Held> {
    let own = own(files);
    let reach = Reach::new(&own);
    let leading = reach.leading(|path, code| !slow(path, code).is_empty());
    let handed = reach
        .handed(|path, kind, code| !slow(path, code).is_empty() || leading.calls_in(path, kind, code).next().is_some());
    let mut held = Vec::new();
    for (path, code) in files {
        for function in functions(code) {
            for locked in locked_parts(function.body) {
                // What a guard holds goes by the lock's name.
                let part = match locked.guard {
                    "" => format!("{}{}", locked.lock, locked.part),
                    guard => locked.part.replace(&format!(" {guard}."), &format!(" {}.", locked.lock)),
                };
                let part = own_code(&part);
                let mut calls = slow(path, &part);
                calls.extend(leading.calls_in(path, function.kind, &part).map(|name| format!("{name}(")));
                let handed = reach.runs_handed(&handed, path, &function, &part);
                calls.extend(handed.into_iter().map(|name| format!("{name}, a closure")));
                if !calls.is_empty() {
                    let (holder, lock) = (function.name.into(), lock_name(path, locked.lock));
                    held.push(Held { path: path.clone(), holder, lock, calls });
                }
            }
        }
    }
    held
}

/// Every lock that `files` hold over a socket call.
fn held_over_sockets(files: &Files) -> Vec<Held> {
    let finder = Finder::new(files);
    held_over(files, |path, code| finder.calls(path, code))
}

/// The requests `code` sends to the console's services itself.
fn service_calls(_: &str, code: &str) -> Vec<String> {
    // Named as `AM_GetTitleInfo`: the service, then the request.
    let is_service = |name: &&str| {
        name.split_once('_').is_some_and(|(service, request)| {
            service.len() > 1
                && service.bytes().all(|letter| letter.is_ascii_uppercase() || letter.is_ascii_digit())
                && request.starts_with(|letter: char| letter.is_ascii_uppercase())
                && request.contains(|letter: char| letter.is_ascii_lowercase())
        })
    };
    let named = calls(code).map(|(_, name)| name).filter(is_service).map(|name| format!("{name}("));
    named.chain(hits(code, SERVICE_PATTERNS).into_iter().map(|(_, call)| call)).collect()
}

/// The waits and socket calls `code` makes itself.
fn blocking_calls(finder: &Finder<'_>, path: &str, code: &str) -> Vec<String> {
    let waits = [WAIT_PATTERNS, EXIT_PATTERNS].into_iter().flat_map(|patterns| hits(code, patterns));
    finder.calls(path, code).into_iter().chain(waits.map(|(_, call)| call)).collect()
}

/// The types whose drop waits or calls a socket.
fn slow_to_drop(files: &Files) -> Vec<String> {
    let (finder, own) = (Finder::new(files), own(files));
    let reach = Reach::new(&own);
    let blocking = reach.leading(|path, code| !blocking_calls(&finder, path, code).is_empty());
    let mut slow = Vec::new();
    for (path, code) in &own {
        for drop in functions(code).into_iter().filter(|function| function.name == "drop") {
            let is_slow = !blocking_calls(&finder, path, drop.body).is_empty()
                || blocking.calls_in(path, drop.kind, drop.body).next().is_some();
            slow.extend(is_slow.then(|| drop.kind.to_string()));
        }
    }
    slow
}

/// The variables of `kind` that jobs in `code` carry along.
fn carried<'a>(code: &'a str, kind: &str) -> Vec<&'a str> {
    let named: Vec<_> = code.match_indices(&format!(": {kind}")).map(|(at, _)| name_before(code, at)).collect();
    // Or by habit, where the file knows the type.
    let by_habit = if words(code).any(|word| word == kind) { kind.to_lowercase() } else { String::new() };
    let mut found = Vec::new();
    for closure in worker_closures(code, INLINE_COMBINATORS) {
        let job = &code[closure];
        let is_made_there =
            |name: &str| ["let ", "let mut "].iter().any(|word| job.contains(&format!("{word}{name} ")));
        for (at, _) in job.match_indices(|letter: char| letter.is_ascii_lowercase()) {
            let name = words(&job[at..]).next().unwrap_or_default();
            // Not half a word, a field or a path.
            let is_variable = !job[..at].ends_with(|before: char| before.is_alphanumeric() || "_.:".contains(before))
                && !job[at + name.len()..].starts_with("::");
            if is_variable && (name == by_habit || named.contains(&name)) && !is_made_there(name) {
                found.push(name);
            }
        }
    }
    found
}

#[test]
fn a_socket_call_under_a_lock_is_found() {
    let sample = r"
        fn look(pool: &Pool) -> bool {
            let mut queue: MutexGuard<'_, Queue> = pool.queue.locked();
            if queue.is_full() {
                drop(queue);
                first.shutdown(how);
                return false;
            }
            second.shutdown(how);
            drop(queue);
            third.shutdown(how);
            for stream in pool.open.locked().values() {
                fourth.shutdown(how);
            }
            if pool.open.locked().is_empty() {
                fifth.shutdown(how);
            }
            pool.open.locked().retain(|stream| {
                sixth.shutdown(how)
            });
            seventh.shutdown(how);
            pool.queue.locked().is_empty()
        }
        fn next() { eighth.shutdown(how); }
        fn pair(pool: &Pool) {
            let (queue, open) = (pool.queue.locked(), true);
            ninth.shutdown(how);
        }
        fn chain(pool: &Pool) {
            if is_ready && let Some(one) = pool.queue.locked().first() {
                tenth.shutdown(how);
            }
            last.shutdown(how);
        }
    ";
    let held = held_over_sockets(&vec![(String::new(), sample.to_string())]);
    let found = held.into_iter().flat_map(|held| held.calls).collect::<Vec<_>>().join(" ");
    let named = |name: &&str| found.contains(&format!("({name}."));
    let names = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "last"];
    let under = ["second", "fourth", "sixth", "ninth", "tenth"];
    assert_eq!(names.into_iter().filter(named).collect::<Vec<_>>(), under, "{found}");
}

#[test]
fn a_lock_is_traced_from_the_screen_and_to_the_socket() {
    let news = r"
struct Page {
    readers: Vec<Reader>,
}
struct Reader {
    stream: Arc<TcpStream>,
}
impl News {
    fn has_news(&self) -> bool { self.is_any_waiting() }
    fn is_any_waiting(&self) -> bool { self.news.read_locked().is_some() }
    fn sweep_all(&self) { self.swept.locked().push(1); }
    fn cut(&self) { end_page(&self.page); }
    fn tidy(&self) {
        let mut news = self.news.write_locked();
        drop(news);
        self.cut();
        news = self.news.write_locked();
        self.cut();
    }
    fn sweep(&self) { let swept = self.swept.locked(); self.cut(); }
    fn close(&self) { self.page.locked().readers.clear(); }
}
fn end_page(page: &TcpStream) { page.shutdown(how); }
    ";
    let files = vec![("server/src/news.rs".to_string(), news.to_string())];
    let screen = "fn frame(news: &News) { news.has_news(); lane.start(app, move || news.sweep_all()); }";
    let screen = vec![("app/src/frame.rs".to_string(), own_code(screen))];
    let held = held_over_sockets(&files);
    let found: Vec<_> = held.iter().map(|held| (&*held.lock, held.calls.join(" "))).collect();
    let expected = [("news", "cut("), ("news", "cut("), ("swept", "cut("), ("page", "readers.clear(")];
    assert_eq!(found, expected.map(|(lock, call)| (lock, call.to_string())));
    assert_eq!(Reach::new(&files).locks_of(&screen, 1).into_keys().collect::<Vec<_>>(), ["news"]);
}

#[test]
fn no_socket_is_called_under_a_lock_of_the_server_or_the_screen() {
    let (files, screen) = (programs(), screen());
    let own = own(&files);
    let taken = Reach::new(&own).locks_of(&screen, 4);
    assert!(taken.contains_key("claims") && taken.contains_key("transfers"), "{taken:?}");
    let is_net = |path: &str| path == "server/src/net.rs" || path.starts_with("server/src/net/");
    let mut faults = held_over_sockets(&files);
    faults.retain(|held| held.path != CLOSING && (is_net(&held.path) || taken.contains_key(&held.lock)));
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn a_closure_run_under_a_lock_is_followed() {
    let tickets = r"
impl Tickets {
    fn claim(&self, path: &str, issue: impl FnOnce(&str, u8) -> String) {
        let tickets = self.tickets.locked();
        tickets.add(path, issue);
    }
    fn renew<F: Fn() -> u8>(&self, from: Vec<(u8, u8)>, issue: F) { self.renewed.locked().push(issue()); }
    fn look(&self, issue: impl Fn() -> u8) { let ticket = *self.ticket.locked(); issue(); }
    fn count(&self, issue: u8) { self.count.locked().push(issue); }
}
impl Shelf {
    fn add(&mut self, path: &str, issue: impl FnOnce(&str, u8) -> String) { self.all.push(issue(path, 1)); }
}
fn drawn(plat: &Plat) -> impl Fn() -> u8 { || plat.secret(1) }
fn ask(tickets: &Tickets) {
    tickets.claim(path, |path, length| draw(path, length));
    tickets.renew(all, drawn(plat));
    tickets.look(|| PS_GenerateRandomBytes(1));
    tickets.count(plat.secret(1));
}
fn draw(path: &str, length: u8) -> String { PS_GenerateRandomBytes(length) }
    ";
    let files = vec![("server/src/tickets.rs".to_string(), tickets.to_string())];
    let held = held_over(&files, service_calls);
    let found: Vec<_> = held.iter().map(|held| (&*held.holder, held.calls.join(" "))).collect();
    let expected = [("claim", "issue, a closure"), ("renew", "issue, a closure")];
    assert_eq!(found, expected.map(|(holder, call)| (holder, call.to_string())));
}

#[test]
fn no_service_of_the_console_is_asked_under_a_lock_of_the_screen() {
    let (files, screen) = (programs(), screen());
    let own = own(&files);
    let taken = Reach::new(&own).locks_of(&screen, 1);
    assert!(taken.contains_key("claims") && taken.contains_key("drawn"), "{taken:?}");
    let mut faults = held_over(&files, service_calls);
    // Its holder alone takes it: nobody else waits.
    let keeps_waiting = |held: &Held| taken.get(&held.lock)?.iter().find(|taker| **taker != held.holder).copied();
    faults.retain(|held| keeps_waiting(held).is_some());
    assert!(faults.is_empty(), "{faults:#?}");
}

#[test]
fn halting_the_server_takes_no_lock_and_leads_to_no_socket_and_no_wait() {
    let files = programs();
    let (finder, own) = (Finder::new(&files), own(&files));
    let reach = Reach::new(&own);
    let blocking = reach.leading(|path, code| !blocking_calls(&finder, path, code).is_empty());
    for (file, kind) in [("server/src/net.rs", "Server"), ("server/src/mdns/mod.rs", "Responder")] {
        let (_, code) = own.iter().find(|(path, _)| path == file).expect(file);
        let (open, end) = find_function_body(code, "halt").expect(file);
        let halt = &code[open..end];
        let mut found = blocking_calls(&finder, file, halt);
        found.extend(
            hits(halt, &[".locked()", ".read_locked()", ".write_locked()", "release("])
                .into_iter()
                .map(|(_, call)| call),
        );
        found.extend(blocking.calls_in(file, kind, halt).map(Into::into));
        assert!(found.is_empty(), "{file}: {found:#?}");
    }
}

#[test]
fn a_job_that_carries_a_variable_is_found() {
    let sample = r"
        fn let_go(&self, server: Server, old: Server) {
            lane.start(app, move || drop(server));
            lane.start(app, move || { let gone = old; });
            lane.start(app, move || { let server = held.locked().take(); drop(server); });
            lane.start(app, move || app.server.port() + server::net::PORT + server_port);
            opt.map(move || server.port());
        }
    ";
    assert_eq!(carried(sample, "Server"), ["server", "old"]);
}

/// The fields holding a `kind` that `code` at `path` empties.
fn emptied<'a>(fields: &Fields<'_>, path: &str, code: &'a str, kind: &str) -> Vec<&'a str> {
    let names = code.match_indices(" = None").map(|(at, _)| name_before(code, at));
    names.filter(|name| fields.may_hold(path, name, kind)).collect()
}

#[test]
fn an_emptied_field_is_known_by_its_type() {
    let holder = |path: &str, kind: &str| {
        (path.to_string(), format!("struct App {{\n    pub leaving: Option<{kind}>,\n    left: bool,\n}}"))
    };
    let files = vec![holder("app/src/app.rs", "Server"), holder("app/src/lights.rs", "Leaving")];
    let found = |path: &str| emptied(&Fields::new(&files), path, "self.leaving = None; self.left = None;", "Server");
    assert_eq!(["app/src/app/serving.rs", "app/src/nav/system.rs"].map(found), [["leaving"]; 2]);
    assert!(found("app/src/lights/leave.rs").is_empty());
}

/// A refused job drops on the thread that offered it.
#[test]
fn the_screen_drops_nothing_slow_and_no_job_of_it_carries_such() {
    let files = programs();
    let (slow, fields) = (slow_to_drop(&files), Fields::new(&files));
    assert!(["Server", "Responder"].iter().all(|kind| slow.iter().any(|name| name == kind)), "{slow:?}");
    let mut faults = Vec::new();
    for source in sources().iter().filter(|source| is_main_ui_file(source)) {
        let code = strip_comments_and_strings(source.shipped());
        for kind in &slow {
            let screen = main_ui_code(source);
            let dropped = emptied(&fields, &source.path, &screen, kind).into_iter().chain(carried(&code, kind));
            faults.extend(dropped.map(|name| format!("{}: {name}, a {kind}", source.path)));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
