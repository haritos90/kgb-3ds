//! Clients that say nothing, and what their listener notes.

use super::*;
use crate::net::waits::UNHEARD_TIMEOUT;

const PHONE: [u8; 4] = [192, 168, 1, 20];
const LAPTOP: [u8; 4] = [192, 168, 1, 21];

/// A listener whose connections look around once and give up.
struct Console {
    server: Server,
    installer: Arc<Installer>,
    state: Arc<State>,
    door: TcpListener,
    start: Instant,
}

/// A client's own end, and the console's.
struct Caller {
    client: TcpStream,
    connection: Connection,
    silent_since: Option<Instant>,
}

impl Console {
    fn new(name: &str) -> Console {
        Console::waiting(name, Timeouts { keep_alive: Duration::ZERO, ..Timeouts::default() })
    }

    fn waiting(name: &str, timeouts: Timeouts) -> Console {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target").join(name);
        let fs: Arc<dyn Fs> = Arc::new(HostFs::new(root).unwrap());
        let (state, start) = (State::new(Settings::default()), Instant::now());
        state.hold_clock(Some(start));
        let system = HostSystem::default();
        system.set_io(MEASURED_IO);
        let system: Arc<dyn System> = Arc::new(system);
        let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
        let storages = Arc::new(Storages::new(fs));
        let server = Server::start_with(system, storages, state.clone(), installer.clone(), 0, timeouts).unwrap();
        Console { server, installer, state, door: TcpListener::bind("127.0.0.1:0").unwrap(), start }
    }

    /// A client that connects from `peer`, now.
    fn call(&self, peer: [u8; 4]) -> Caller {
        let client = TcpStream::connect(self.door.local_addr().unwrap()).unwrap();
        let (served, _) = self.door.accept().unwrap();
        served.set_nonblocking(true).unwrap();
        let system = self.server.pool.context.system.clone();
        let connection = Connection::new(Arc::new(served), peer.into(), system, Deadlines::default());
        Caller { client, connection, silent_since: Some(self.state.now()) }
    }

    /// The worker looks at `caller` once, `after` the start.
    fn look(&self, caller: &mut Caller, after: Duration) -> bool {
        self.state.hold_clock(Some(self.start + after));
        is_ready(&self.server.pool, &mut caller.connection, &mut caller.silent_since)
    }

    /// The laptop stayed silent, just now.
    fn note_laptop(&self) {
        self.server.silence().note(LAPTOP.into(), self.state.now());
    }

    fn is_shared(&self) -> bool {
        self.server.silence().is_shared(self.state.now())
    }

    fn has_heard(&self) -> bool {
        self.state.has_heard(self.server.buffers())
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.server.stop();
        self.installer.stop();
    }
}

#[test]
fn silence_is_shared_by_two_devices_never_by_one() {
    let silence = Silence::default();
    let now = Instant::now();
    for _ in 0..100 {
        silence.note(PHONE.into(), now);
        assert!(!silence.is_shared(now));
    }
    silence.note(LAPTOP.into(), now);
    assert!(silence.is_shared(now));
}

#[test]
fn a_silent_device_is_forgotten_after_three_minutes() {
    let silence = Silence::default();
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    silence.note(PHONE.into(), at(0));
    silence.note(LAPTOP.into(), at(179));
    assert!(silence.is_shared(at(179)));
    assert!(!silence.is_shared(at(180)), "the phone is forgotten");
    silence.note(PHONE.into(), at(359));
    assert!(!silence.is_shared(at(359)), "and so is the laptop");
    // The same device again is remembered longer.
    silence.note(PHONE.into(), at(400));
    silence.note(LAPTOP.into(), at(579));
    assert!(silence.is_shared(at(579)) && !silence.is_shared(at(580)));
}

#[test]
fn a_client_is_silent_after_five_seconds_and_no_sooner() {
    let console = Console::new("net-unit-silent");
    console.note_laptop();
    let mut caller = console.call(PHONE);
    for after in [0, 1000, 4999] {
        assert!(!console.look(&mut caller, Duration::from_millis(after)));
        assert!(!console.is_shared(), "after {after} ms");
    }
    assert!(!console.look(&mut caller, Duration::from_millis(5000)));
    assert!(console.is_shared());
    assert_eq!(caller.silent_since, None, "noted once");
    assert!(!console.has_heard());
}

#[test]
fn the_connections_of_one_device_are_one() {
    let console = Console::new("net-unit-one-device");
    for _ in 0..4 {
        let mut caller = console.call(PHONE);
        caller.silent_since = Some(console.start);
        console.look(&mut caller, Duration::from_secs(60));
        assert_eq!(caller.silent_since, None);
    }
    assert!(!console.is_shared());
}

#[test]
fn a_client_is_heard_by_its_first_bytes_whatever_they_are() {
    let hello = b"\x16\x03\x01\x00\xc8\x01\x00\x00\xc4\x03\x03".as_slice();
    let upload = b"PUT /long.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 999999\r\n\r\nx";
    for bytes in [hello, b"G", upload] {
        let console = Console::new("net-unit-heard");
        console.note_laptop();
        let mut caller = console.call(PHONE);
        assert!(!console.look(&mut caller, Duration::ZERO));
        assert!(!console.has_heard(), "connected and silent");
        caller.client.write_all(bytes).unwrap();
        let mut first = [0];
        wait_until(|| caller.connection.stream.peek(&mut first).is_ok(), "the first bytes");
        assert!(console.look(&mut caller, Duration::from_secs(60)));
        assert!(console.has_heard() && !console.state.has_heard((0, 0)));
        assert!(!console.is_shared(), "late, but not silent");
        assert_eq!(caller.silent_since, None, "and never silent again");
    }
}

#[test]
fn a_client_that_left_is_not_a_silent_one() {
    let console = Console::new("net-unit-left");
    console.note_laptop();
    let mut caller = console.call(PHONE);
    drop(caller.client);
    let mut first = [0];
    wait_until(|| caller.connection.stream.peek(&mut first).is_ok(), "the end of the connection");
    console.state.hold_clock(Some(console.start + Duration::from_secs(60)));
    assert!(!is_ready(&console.server.pool, &mut caller.connection, &mut caller.silent_since));
    assert!(!console.is_shared() && !console.has_heard());
}

#[test]
fn a_worker_notes_the_silent_client_it_serves() {
    let timeouts = Timeouts { queue: LONG, keep_alive: LONG, check: Duration::from_millis(1), ..Timeouts::default() };
    let console = Console::waiting("net-unit-served", timeouts);
    let _quiet = TcpStream::connect(("127.0.0.1", console.server.port())).unwrap();
    let is_noted = || {
        console.state.hold_clock(Some(console.state.now() + UNHEARD_TIMEOUT));
        console.server.silence().last() == Some(Ipv4Addr::LOCALHOST.into())
    };
    wait_until(is_noted, "the silent client");
    assert!(!console.has_heard());
}
