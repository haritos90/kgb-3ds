//! One address's share of the workers and the queue.

use std::io::Read;

use super::*;
use crate::auth::base64;
use crate::config::AppPassword;
use crate::net::queue::MAX_WAITING_CONNECTIONS;
use crate::tests::waiting::{PATIENCE, wait_until};

pub(super) const STRANGER: [u8; 4] = [192, 168, 1, 66];
const FRIEND: [u8; 4] = [192, 168, 1, 20];
const PASSWORD: &str = "kmtprvxehwqabzcn";
/// A head that never ends.
pub(super) const HALF: &str = "GET / HTTP/1.1\r\n";
/// A test client's longest wait for an answer.
const ANSWER_WAIT: Duration = PATIENCE;

/// A server with a password, met from any address.
pub(super) struct Console {
    pub server: Server,
    installer: Arc<Installer>,
    state: Arc<State>,
    door: TcpListener,
}

impl Console {
    pub fn new(name: &str) -> Console {
        Console::on(HostSystem::default(), name, LONG)
    }

    /// Runs on `system`; connections wait `queue` for a worker.
    pub fn on(system: HostSystem, name: &str, queue: Duration) -> Console {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target").join(name);
        let fs: Arc<dyn Fs> = Arc::new(HostFs::new(root).unwrap());
        let app_password = AppPassword::parse(PASSWORD);
        assert!(app_password.is_some());
        let state = State::new(Settings { has_app_password: true, app_password, ..Settings::default() });
        let system: Arc<dyn System> = Arc::new(system);
        let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
        let http = Deadlines { head: LONG, crowded_head: LONG, ..Deadlines::default() };
        let timeouts = Timeouts { http, queue, keep_alive: LONG, ..Timeouts::default() };
        let storages = Arc::new(Storages::new(fs));
        let server = Server::start_with(system, storages, state.clone(), installer.clone(), 0, timeouts).unwrap();
        Console { server, installer, state, door: TcpListener::bind("127.0.0.1:0").unwrap() }
    }

    /// A connection that came from `peer` and sent `head`.
    pub fn call(&self, peer: [u8; 4], head: &str) -> TcpStream {
        let mut client = TcpStream::connect(self.door.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(ANSWER_WAIT)).unwrap();
        client.write_all(head.as_bytes()).unwrap();
        let (served, _) = self.door.accept().unwrap();
        served.set_nonblocking(true).unwrap();
        assert!(queue_up(&self.server.pool, served, IpAddr::from(peer)));
        client
    }

    /// Connections served and waiting.
    pub fn held(&self) -> usize {
        self.state.connections() as usize
    }

    pub fn is_anyone_waiting(&self) -> bool {
        !self.server.pool.queue.locked().waiting.is_empty()
    }

    /// Waits until every connection ended.
    pub fn empty(&self) {
        wait_until(|| self.held() == 0, "the connections' end");
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.server.stop();
        self.installer.stop();
    }
}

/// A program's request with the app password.
fn signed() -> String {
    let password = base64::encode(format!("x:{PASSWORD}").as_bytes());
    format!("GET /:api/types HTTP/1.1\r\nHost: 192.168.1.30\r\nAuthorization: Basic {password}\r\n\r\n")
}

/// The status line `client` is answered with.
pub(super) fn answered(client: &mut TcpStream) -> String {
    let mut line = [0; 12];
    client.read_exact(&mut line).unwrap();
    String::from_utf8_lossy(&line).into_owned()
}

#[test]
fn a_silent_address_leaves_half_the_workers_and_the_queue() {
    let console = Console::new("net-unit-shares");
    let mut silent: Vec<_> = (0..WORKERS + MAX_WAITING_CONNECTIONS).map(|_| console.call(STRANGER, HALF)).collect();
    let share = WORKERS / 2 + MAX_WAITING_CONNECTIONS / 2;
    assert_eq!(console.held(), share);
    silent[share..].iter_mut().for_each(|turned| assert_eq!(answered(turned), "HTTP/1.1 503"));
    for _ in 0..WORKERS {
        assert_eq!(answered(&mut console.call(FRIEND, &signed())), "HTTP/1.1 200");
    }
    assert!(console.held() >= share);
}

#[test]
fn an_address_let_in_takes_every_worker_and_place() {
    let console = Console::new("net-unit-shares-known");
    let all = WORKERS + MAX_WAITING_CONNECTIONS;
    assert_eq!(answered(&mut console.call(FRIEND, &signed())), "HTTP/1.1 200");
    console.empty();
    let mut many = Vec::new();
    for _ in 0..all {
        many.push(console.call(FRIEND, HALF));
        wait_until(|| many.len() > WORKERS || !console.is_anyone_waiting(), "a worker");
    }
    assert_eq!(console.held(), all);
    drop(many);
    console.empty();
    // Everyone signed out: a share again, as for a stranger.
    console.state.sign_out_all();
    let again: Vec<_> = (0..all).map(|_| console.call(FRIEND, HALF)).collect();
    assert_eq!((again.len(), console.held()), (all, WORKERS / 2 + MAX_WAITING_CONNECTIONS / 2));
}
