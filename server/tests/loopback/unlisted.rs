//! `X-Unlisted` lists a request as no job, with Debug on.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use server::config::{Settings, UndoSpace};
use server::host::{HostFs, HostSystem};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space, Worker};

use crate::fixture::{Ask, Client, Fixture, ask, spawn, wait_until};
use crate::waiting::PATIENCE;

const HIDE: &[(&str, &str)] = &[("X-Unlisted", "1")];
const MOVE_TO: &[(&str, &str)] = &[("X-Unlisted", "1"), ("Destination", "/moved.txt")];
const COPY_TO: &[(&str, &str)] = &[("X-Unlisted", "1"), ("Destination", "/copied.txt")];
/// Each request, with the status it ends in.
const ASKS: [(Ask<'static>, u16); 6] = [
    (ask("PUT", "/put.txt", HIDE, b"x"), 201),
    (ask("GET", "/get.txt", HIDE, b""), 200),
    (ask("DELETE", "/delete.txt", HIDE, b""), 204),
    (ask("MKCOL", "/made", HIDE, b""), 201),
    (ask("MOVE", "/move.txt", MOVE_TO, b""), 201),
    (ask("COPY", "/copy.txt", COPY_TO, b""), 201),
];

/// Holds every file operation of a card while shut.
struct Gate {
    is_shut: AtomicBool,
    /// Operations of requests that have reached the gate.
    reached: AtomicUsize,
}

impl Gate {
    const fn new() -> Self {
        Gate { is_shut: AtomicBool::new(false), reached: AtomicUsize::new(0) }
    }

    fn pass(&self) {
        // The server's own work at its start is no request.
        if thread::current().name() == Some(Worker::Connection.as_str()) {
            self.reached.fetch_add(1, Ordering::AcqRel);
        }
        wait_until(|| !self.is_shut.load(Ordering::Acquire));
    }

    fn shut(&self) -> Shut<'_> {
        self.reached.store(0, Ordering::Release);
        self.is_shut.store(true, Ordering::Release);
        Shut(self)
    }
}

/// Opens its gate when dropped, even after a failure.
struct Shut<'a>(&'a Gate);

impl Drop for Shut<'_> {
    fn drop(&mut self) {
        self.0.is_shut.store(false, Ordering::Release);
    }
}

static PLAIN: Gate = Gate::new();
static DEBUGGING: Gate = Gate::new();

/// A card whose operations wait at a shut gate.
struct Gated {
    card: HostFs,
    gate: &'static Gate,
}

struct GatedFile {
    file: Box<dyn FileRead>,
    gate: &'static Gate,
}

impl FileRead for GatedFile {
    fn size(&self) -> u64 {
        self.file.size()
    }
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.gate.pass();
        self.file.read_at(offset, buffer)
    }
}

impl Fs for Gated {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        Ok(Box::new(GatedFile { file: self.card.open(path)?, gate: self.gate }))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.gate.pass();
        self.card.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.gate.pass();
        self.card.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.gate.pass();
        self.card.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.gate.pass();
        self.card.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.gate.pass();
        self.card.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.gate.pass();
        self.card.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.card.space()
    }
}

/// A server over `card`, with the files `ASKS` need.
fn serving(is_debug: bool, card: fn(HostFs) -> Arc<dyn Fs>) -> Fixture {
    let settings = Settings { undo_space: UndoSpace::OFF, is_pin_enabled: false, is_debug, ..Settings::default() };
    let fixture = Fixture::over(&settings, HostSystem::default(), None, card);
    for name in ["get.txt", "delete.txt", "move.txt", "copy.txt"] {
        std::fs::write(fixture.root.join(name), b"0123456789").unwrap();
    }
    fixture
}

/// What the job list showed while the card was shut.
struct Held {
    transfers: String,
    is_writing: bool,
    status: u16,
}

/// Sends `ask` to a shut card, then reads the jobs.
fn hold(fixture: &Fixture, gate: &'static Gate, ask: &Ask<'static>) -> Held {
    let shut = gate.shut();
    let Ask { method, path, headers, body } = *ask;
    let port = fixture.server.port();
    let (sent, answer) = mpsc::channel();
    spawn(move || {
        let _ = sent.send(Client::new(port).request(method, path, headers, body).status);
    });
    wait_until(|| gate.reached.load(Ordering::Acquire) > 0);
    let transfers = fixture.call("GET", "/:api/transfers", &[], b"").text().to_string();
    let is_writing = fixture.state.is_writing();
    drop(shut);
    Held { transfers, is_writing, status: answer.recv_timeout(PATIENCE).unwrap() }
}

#[test]
fn without_debug_the_header_leaves_a_request_listed() {
    let fixture = serving(false, |card| Arc::new(Gated { card, gate: &PLAIN }));
    for (ask, status) in ASKS {
        let held = hold(&fixture, &PLAIN, &ask);
        let row = format!(r#""name":"{}""#, ask.path);
        let what = format!("{} {}", ask.method, ask.path);
        assert!(held.transfers.contains(&row), "{what}: {}", held.transfers);
        assert_eq!((held.status, held.is_writing), (status, ask.method != "GET"), "{what}");
        wait_until(|| fixture.call("GET", "/:api/recent", &[], b"").text().contains(&row));
    }
}

#[test]
fn with_debug_the_header_hides_a_request() {
    let fixture = serving(true, |card| Arc::new(Gated { card, gate: &DEBUGGING }));
    for (ask, status) in ASKS {
        let held = hold(&fixture, &DEBUGGING, &ask);
        let what = format!("{} {}", ask.method, ask.path);
        assert_eq!((held.status, held.transfers.as_str(), held.is_writing), (status, "[]", false), "{what}");
    }
    assert!(fixture.state.finished().is_empty());
}
