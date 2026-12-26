//! A server on a loopback port and its client.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use server::config::Settings;
use server::host::{HostFs, HostSystem};
use server::http::Deadlines;
use server::install::Installer;
use server::net::waits::{Deadline, WAITING_CHECK, Wake};
use server::net::{Server, Timeouts};
use server::platform::Titles;
use server::platform::{Entry, FileRead, FileWrite, Fs, Sockets, Space};
use server::signature::{Key, RELEASE_KEY};
use server::state::State;
use server::storage::joined::Storages;
use server::storage::saves::Saves;
use server::storage::{GameCardSlot, Storage};

use crate::waiting::{self, LONG, PATIENCE};

mod auth;
mod held;

pub use held::Held;

pub use auth::{
    LONG_LOCK, NAND_PIN, PAGE_PIN, PIN_WINDOW, base64, lock_for_long, nand_cookie, nand_realm, pass, realm,
    session_cookie, show_nand_pin, wrong_basic, wrong_pin,
};

static NEXT: AtomicU64 = AtomicU64::new(0);
/// Past any wait of a test client.
const HOUR: Duration = Duration::from_hours(1);
/// Limits that no reply here waits for.
pub const PATIENT: Timeouts = Timeouts {
    http: Deadlines { head: HOUR, crowded_head: HOUR, small_body: HOUR, stall: HOUR, picture_wait: HOUR },
    queue: HOUR,
    // A refused sender goes on until it is let go.
    linger: Duration::from_secs(2),
    keep_alive: HOUR,
    check: WAITING_CHECK,
    stop: LONG,
};
/// Its clock for sign-ins and pictures stands still.
pub struct Fixture {
    pub server: Server,
    pub state: Arc<State>,
    pub installer: Arc<Installer>,
    pub root: PathBuf,
    pub system: Arc<HostSystem>,
    /// Empty until a test inserts a game card.
    pub slot: GameCardSlot,
    /// The storages as the console's Files tab holds them.
    pub storages: Arc<Storages>,
    kept: Kept,
}
impl Fixture {
    pub fn new() -> Self {
        Self::configured(&Settings { is_pin_enabled: false, ..Settings::default() }, HostSystem::default(), None)
    }
    /// A server that waits on clients as `timeouts` say.
    pub fn timed(timeouts: Timeouts) -> Self {
        let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
        Self::serving(
            &quiet,
            HostSystem::default(),
            None,
            |fs| Arc::new(fs),
            Serving { timeouts, ..Serving::default() },
        )
    }
    pub fn configured(settings: &Settings, system: HostSystem, space: Option<Space>) -> Self {
        Self::over(settings, system, space, |fs| Arc::new(fs))
    }
    pub fn over(
        settings: &Settings,
        system: HostSystem,
        space: Option<Space>,
        card: fn(HostFs) -> Arc<dyn Fs>,
    ) -> Self {
        Self::serving(settings, system, space, card, Serving::default())
    }
    /// The worst case: the server is handed writable NAND.
    pub fn with_nand(settings: &Settings) -> Self {
        Self::serving(
            settings,
            HostSystem::default(),
            None,
            |fs| Arc::new(fs),
            Serving { nand: true, ..Serving::default() },
        )
    }
    /// Writable NAND on stand-in FAT cards.
    pub fn with_card_nand(settings: &Settings) -> Self {
        Self::serving(
            settings,
            HostSystem::default(),
            None,
            |fs| Arc::new(fs.with_card_names()),
            Serving { nand: true, nand_card_names: true, ..Serving::default() },
        )
    }
    /// Releases signed by `key` install over the running app.
    pub fn trusting(settings: &Settings, system: HostSystem, key: Key) -> Self {
        Self::serving(settings, system, None, |fs| Arc::new(fs), Serving { key, ..Serving::default() })
    }
    fn serving(
        settings: &Settings,
        host_system: HostSystem,
        space: Option<Space>,
        card: fn(HostFs) -> Arc<dyn Fs>,
        Serving { nand, nand_card_names, timeouts, key }: Serving,
    ) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/loopback").join(format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("3ds/kgb")).unwrap();
        let mut fs = HostFs::new(&root).unwrap();
        if let Some(space) = space {
            fs = fs.with_space(space);
        }
        let state = State::new(*settings);
        state.hold_clock(Some(Instant::now()));
        auth::show_pin(&state, PAGE_PIN);
        show_nand_pin(&state, PIN_WINDOW, NAND_PIN);
        let system = Arc::new(host_system);
        let card = card(fs);
        let slot = GameCardSlot::default();
        let mut storages = Storages::new(card.clone()).with_game_card(slot.clone());
        if system.saves.is_some() {
            storages = storages.with_saves(Arc::new(Saves::new(system.clone() as Arc<dyn Titles>)));
        }
        if nand {
            let member = |storage: Storage| -> Option<Arc<dyn Fs>> {
                let at = nand_root(&root, storage);
                fs::create_dir_all(&at).unwrap();
                let fs = HostFs::new(at).unwrap().on(storage);
                let fs = if nand_card_names { fs.with_card_names() } else { fs };
                Some(Arc::new(fs))
            };
            storages = storages.with_nand(member(Storage::CtrNand), member(Storage::TwlNand)).with_nand_writes();
        }
        let installer = Installer::start_trusting(system.clone(), card, state.clone(), key).unwrap();
        let storages = Arc::new(storages);
        let server =
            Server::start_with(system.clone(), storages.clone(), state.clone(), installer.clone(), 0, timeouts)
                .unwrap();
        Self { server, state, installer, root, system, slot, storages, kept: Kept::default() }
    }
    /// Shows `pin` in the page PIN's window, as Home would.
    pub fn show_pin(&self, pin: &str) {
        auth::show_pin(&self.state, pin);
    }
    /// Shows `pin` as the NAND PIN, `windows` later.
    pub fn show_nand_pin(&self, windows: u32, pin: &str) {
        show_nand_pin(&self.state, PIN_WINDOW + windows, pin);
    }
    /// The middle of the PINs' `window`.
    pub fn in_window(&self, window: u32) -> Instant {
        auth::in_window(&self.state, window)
    }
    /// A new connection of its own.
    pub fn connect(&self) -> Client {
        Client::new(self.server.port())
    }
    /// A request on a connection kept from an earlier call.
    pub fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Response {
        self.kept.call(self.server.port(), method, path, headers, body)
    }
    /// The log once the server is at rest.
    pub fn logged_at_rest(&self) -> Vec<String> {
        self.kept.close();
        wait_until(|| self.state.connections() == 0);
        self.logged()
    }
    /// The log in English, oldest first.
    pub fn logged(&self) -> Vec<String> {
        self.state
            .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
    }
}
/// What a fixture's server holds besides the card.
struct Serving {
    /// Writable NAND, the worst case.
    nand: bool,
    /// Uses stand-in card naming on NAND parts too.
    nand_card_names: bool,
    timeouts: Timeouts,
    /// Whose releases may replace the running app.
    key: Key,
}
impl Default for Serving {
    fn default() -> Self {
        Serving { nand: false, nand_card_names: false, timeouts: PATIENT, key: RELEASE_KEY }
    }
}
/// One request a client could send.
pub struct Ask<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
}
pub const fn ask<'a>(method: &'a str, path: &'a str, headers: &'a [(&'a str, &'a str)], body: &'a [u8]) -> Ask<'a> {
    Ask { method, path, headers, body }
}
/// A host file's cluster.
pub fn cluster() -> u64 {
    HostFs::new(env!("CARGO_MANIFEST_DIR")).unwrap().cluster().unwrap()
}
/// A card with `count` clusters free.
pub fn clusters(count: u64) -> Space {
    Space { free: count * cluster(), total: 100 * cluster() }
}
/// The host folder of a NAND part or game card.
pub fn nand_root(card: &Path, storage: Storage) -> PathBuf {
    card.with_extension(match storage {
        Storage::CtrNand => "ctrnand",
        Storage::GameCard => "gamecard",
        _ => "twlnand",
    })
}
/// Waits until `check` holds; a hang fails the test.
#[track_caller]
pub fn wait_until(check: impl FnMut() -> bool) {
    waiting::wait_until(check, "the server");
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.kept.close();
        self.server.stop();
        if !std::thread::panicking() {
            wait_until(|| self.state.connections() == 0);
        }
        let _ = fs::remove_dir_all(&self.root);
        for storage in [Storage::CtrNand, Storage::TwlNand, Storage::GameCard] {
            let _ = fs::remove_dir_all(nand_root(&self.root, storage));
        }
    }
}
pub struct Socket(pub TcpStream);
impl Read for Socket {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if !HostSystem::default().readable(self.0.as_raw_fd(), Deadline::after(PATIENCE), Wake::Prompt)? {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "test response stalled"));
        }
        self.0.read(bytes)
    }
}
pub struct Client {
    pub input: BufReader<Socket>,
}
/// Connections kept waiting; any more close after their reply.
const WAITING: usize = 2;
/// Connections to one server, kept between requests.
#[derive(Default)]
pub struct Kept(Mutex<Vec<Client>>);
impl Kept {
    /// A request on a kept connection, or a new one.
    pub fn call(&self, port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Response {
        let waiting = self.0.lock().unwrap().pop();
        // A kept connection the server closed is replaced.
        let reused = waiting.and_then(|mut client| {
            let response = client.try_request(method, path, headers, body)?;
            Some((client, response))
        });
        let (client, response) = reused.unwrap_or_else(|| {
            let mut client = Client::new(port);
            let response = client.request(method, path, headers, body);
            (client, response)
        });
        let mut waiting = self.0.lock().unwrap();
        let is_closing = response.headers.get("connection").is_some_and(|value| value.eq_ignore_ascii_case("close"));
        // An interim reply leaves the real one unread.
        let is_final = response.status >= 200 && client.input.buffer().is_empty();
        if !is_closing && is_final && waiting.len() < WAITING {
            waiting.push(client);
        }
        response
    }
    pub fn close(&self) {
        self.0.lock().unwrap().clear();
    }
}
pub struct Response {
    pub status: u16,
    pub headers: HashMap<String, String>,
    /// Every `Set-Cookie` value, in order.
    pub cookies: Vec<String>,
    pub body: Vec<u8>,
}
impl Response {
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap()
    }
}
impl Client {
    pub fn new(port: u16) -> Self {
        Self { input: BufReader::new(Socket(TcpStream::connect(("127.0.0.1", port)).unwrap())) }
    }
    pub fn send(&mut self, bytes: &[u8]) {
        let _ = self.input.get_mut().0.write_all(bytes);
    }
    pub fn request(&mut self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Response {
        self.send_request(method, path, headers, body);
        self.response(method == "HEAD")
    }
    /// The reply, or none if the server closed the connection.
    pub fn try_request(&mut self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Option<Response> {
        self.send_request(method, path, headers, body);
        self.try_response(method == "HEAD")
    }
    fn send_request(&mut self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) {
        let mut head = format!("{method} {path} HTTP/1.1\r\nContent-Length: {}\r\n", body.len());
        if !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("host")) {
            head.push_str("Host: localhost\r\n");
        }
        for (name, value) in headers {
            write!(head, "{name}: {value}\r\n").unwrap();
        }
        head.push_str("\r\n");
        self.send(head.as_bytes());
        self.send(body);
    }
    #[expect(clippy::panic, reason = "test helper fails the test")]
    pub fn response(&mut self, is_head: bool) -> Response {
        self.try_response(is_head).unwrap_or_else(|| panic!("missing response: the server closed the connection"))
    }
    #[expect(clippy::panic, reason = "test helper fails the test")]
    fn try_response(&mut self, is_head: bool) -> Option<Response> {
        let mut line = String::new();
        let read = self.input.read_line(&mut line);
        let is_closed = |kind: io::ErrorKind| {
            matches!(
                kind,
                io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted | io::ErrorKind::BrokenPipe
            )
        };
        if read.as_ref().is_ok_and(|read| *read == 0) || read.as_ref().is_err_and(|error| is_closed(error.kind())) {
            return None;
        }
        read.unwrap();
        let status: u16 =
            line.split_whitespace().nth(1).unwrap_or_else(|| panic!("missing response: {line:?}")).parse().unwrap();
        let (mut headers, mut cookies) = (HashMap::new(), Vec::new());
        loop {
            line.clear();
            self.input.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.trim_end().split_once(':').unwrap();
            if name.eq_ignore_ascii_case("set-cookie") {
                cookies.push(value.trim().to_string());
            }
            headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
        }
        let mut body = Vec::new();
        if !is_head && status != 100 && status != 204 && status != 304 {
            if headers.get("transfer-encoding").is_some_and(|value| value == "chunked") {
                loop {
                    line.clear();
                    self.input.read_line(&mut line).unwrap();
                    let n = usize::from_str_radix(line.trim(), 16).unwrap();
                    if n == 0 {
                        line.clear();
                        self.input.read_line(&mut line).unwrap();
                        break;
                    }
                    let before = body.len();
                    body.resize(before + n, 0);
                    self.input.read_exact(&mut body[before..]).unwrap();
                    let mut ending = [0; 2];
                    self.input.read_exact(&mut ending).unwrap();
                    assert_eq!(&ending, b"\r\n");
                }
            } else if let Some(n) = headers.get("content-length") {
                body.resize(n.parse().unwrap(), 0);
                self.input.read_exact(&mut body).unwrap();
            }
        }
        Some(Response { status, headers, cookies, body })
    }
}
/// A card where looking up `/panic` hits a bug.
pub struct Faulty(pub HostFs);
impl Fs for Faulty {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        assert!(path != "/panic", "a handler bug");
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }
}
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
pub fn spawn(work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name("test-client".into()).spawn(work).unwrap();
}
pub fn cia(title: u64, content: usize) -> Vec<u8> {
    let mut bytes = vec![0xAB; 0x2240 + content];
    bytes[..0x2040].fill(0);
    bytes[..4].copy_from_slice(&0x2020u32.to_le_bytes());
    bytes[0x10..0x14].copy_from_slice(&0x200u32.to_le_bytes());
    bytes[0x18..0x20].copy_from_slice(&(content as u64).to_le_bytes());
    bytes[0x2040..0x2044].copy_from_slice(&0x10004u32.to_be_bytes());
    bytes[0x21CC..0x21D4].copy_from_slice(&title.to_be_bytes());
    bytes
}
pub fn ticket(title: u64) -> Vec<u8> {
    let mut bytes = vec![0; 0x350];
    bytes[..4].copy_from_slice(&0x10004u32.to_be_bytes());
    bytes[0x1DC..0x1E4].copy_from_slice(&title.to_be_bytes());
    bytes
}
pub fn ranged(fixture: &Fixture, path: &str, all: &[u8], start: usize, end: usize) -> Response {
    let range = format!("bytes {start}-{}/{}", end - 1, all.len());
    fixture.call("PUT", path, &[("Content-Range", &range)], &all[start..end])
}
pub fn received(fixture: &Fixture, path: &str) -> u64 {
    bytes_held(fixture, &format!("/:api/part?path={path}"))
}
/// The bytes held toward an install of the package `name`.
pub fn held(fixture: &Fixture, name: &str) -> u64 {
    bytes_held(fixture, &format!("/:api/install/{name}"))
}
fn bytes_held(fixture: &Fixture, address: &str) -> u64 {
    let response = fixture.call("POST", address, &[], b"");
    assert_eq!(response.status, 200, "{}", response.text());
    response.text().trim_start_matches("{\"received\":").split([',', '}']).next().unwrap().parse().unwrap()
}
/// Sends part of a ranged body, then stalls or drops.
pub fn interrupted(fixture: &Fixture, path: &str, all: &[u8], start: usize, sent: usize, drops: bool) -> Client {
    let mut client = fixture.connect();
    let head = format!(
        "PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\n\r\n",
        all.len() - 1,
        all.len(),
        all.len() - start
    );
    client.send(head.as_bytes());
    client.send(&all[start..start + sent]);
    if drops {
        client.input.get_mut().0.shutdown(Shutdown::Both).unwrap();
    }
    client
}
/// Sends part of a body, hangs up, waits.
#[expect(clippy::panic, reason = "test helper fails the test")]
pub fn hung_up(fixture: &Fixture, path: &str, all: &[u8], start: usize, sent: usize) {
    let mut client = interrupted(fixture, path, all, start, sent, false);
    client.input.get_ref().0.shutdown(Shutdown::Write).unwrap();
    let mut rest = Vec::new();
    client
        .input
        .read_to_end(&mut rest)
        .unwrap_or_else(|error| panic!("{path}: the server kept the hung-up upload: {error}"));
}
