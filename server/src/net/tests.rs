//! The pool: its threads, its port and its Bonjour name.

use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use super::*;
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::{HostFs, HostSystem};
use crate::platform::{Fs, MEASURED_IO, Pacing};
use crate::tests::waiting::{LONG, PATIENCE, at_once, wait_until};

mod ends;
mod shares;
mod silence;

/// A server without connections, whose listener waits for good.
fn idle(name: &str) -> (Server, Arc<Installer>, Receiver<()>) {
    let fs: Arc<dyn Fs> = Arc::new(HostFs::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap());
    let (system, state) = (HostSystem::default(), State::new(Settings::default()));
    let (told, waits) = mpsc::channel();
    *system.on_idle.locked() = Some(told);
    let system: Arc<dyn System> = Arc::new(system);
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    let server = Server::start(system, Arc::new(Storages::new(fs)), state, installer.clone(), 0).unwrap();
    waits.recv_timeout(PATIENCE).unwrap();
    (server, installer, waits)
}

#[test]
fn a_halt_wakes_a_listener_and_a_worker_that_nobody_calls() {
    let (server, installer, _waits) = idle("../target/net-unit-idle");
    server.halt();
    wait_until(|| server.has_stopped(), "the listener's end");
    assert!(TcpListener::bind(("0.0.0.0", server.port())).is_ok(), "its port is free");
    wait_until(|| server.pool.queue.locked().live == 0, "the worker's end");
    installer.stop();
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_halt_never_waits_for_the_listener_or_a_worker() {
    let (server, installer, _waits) = idle("../target/net-unit-halt");
    let (halted, halts) = mpsc::channel();
    let pool = &server.pool;
    // A halt that takes any of these hangs here.
    let held = (pool.accept_exited.held(), pool.queue.locked(), pool.connections.locked(), pool.closing.held());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            server.halt();
            halted.send(()).unwrap();
        });
        let has_returned = halts.recv_timeout(PATIENCE).is_ok();
        drop(held);
        assert!(has_returned, "a halt waits");
    });
    installer.stop();
}

#[test]
fn a_start_without_threads_fails_and_waits_for_none() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/net-unit");
    let fs: Arc<dyn Fs> = Arc::new(HostFs::new(root).unwrap());
    let state = State::new(Settings::default());
    let installer = Installer::start(Arc::new(HostSystem::default()), fs.clone(), state.clone()).unwrap();
    let mut crowded = HostSystem::default();
    crowded.has_no_threads = true;
    // A stop awaiting a thread never started waits this long.
    let timeouts = Timeouts { stop: LONG, ..Timeouts::default() };
    let storages = Arc::new(Storages::new(fs));
    let start = || Server::start_with(Arc::new(crowded), storages, state, installer.clone(), 0, timeouts);
    let refused = at_once(start).err().unwrap();
    assert_eq!(Failure::of_io(&refused), Failure::NoThread);
    installer.stop();
}

#[test]
fn a_taken_port_names_its_row_and_keeps_its_kind() {
    let taken = TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let state = State::new(Settings::default());
    let system = HostSystem::default();
    let refused = bind(&system, system.io(), &state, port).err().unwrap();
    assert_eq!((Failure::of_io(&refused), refused.kind()), (Failure::PortUnavailable, io::ErrorKind::AddrInUse));
}

/// Notes the sizes asked for; may refuse all but zero.
#[derive(Default)]
struct Asked {
    sizes: Mutex<Vec<(u32, u32)>>,
    is_plain_only: bool,
}

impl Sockets for Asked {
    fn listen_sized(&self, port: u16, receive: u32, send: u32) -> io::Result<TcpListener> {
        self.sizes.locked().push((receive, send));
        if self.is_plain_only && (receive, send) != (0, 0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        HostSystem::default().listen_sized(port, receive, send)
    }
    fn tune(&self, _: &TcpStream) {}
    fn readable(&self, _: RawFd, _: Deadline, _: Wake<'_>) -> io::Result<bool> {
        Ok(false)
    }
    fn writable(&self, _: RawFd, _: Deadline) -> io::Result<bool> {
        Ok(false)
    }
}

#[test]
fn a_plain_listener_opens_as_a_sized_one_does_but_asks_for_no_buffers() {
    let state = State::new(Settings::default());
    let plain = Io { socket: 0, receive_buffer: 0, send_buffer: 0, ..MEASURED_IO };
    let measured = (MEASURED_IO.receive_buffer, MEASURED_IO.send_buffer);
    for (io, is_plain_only, asked, got) in [
        (plain, false, vec![(0, 0)], (0, 0)),
        (MEASURED_IO, false, vec![measured], measured),
        (MEASURED_IO, true, vec![measured, (0, 0)], (0, 0)),
    ] {
        let system = Asked { is_plain_only, ..Asked::default() };
        assert_eq!(bind(&system, io, &state, 0).unwrap().buffers, got);
        assert_eq!(*system.sizes.locked(), asked);
    }
}

#[test]
fn a_host_listens_on_the_address_it_names() {
    let state = State::new(Settings::default());
    let mut system = HostSystem::default();
    let sized = Io { socket: 0x4000, ..system.io() };
    for io in [system.io(), sized] {
        assert!(bind(&system, io, &state, 0).unwrap().listener.local_addr().unwrap().ip().is_unspecified());
    }
    system.listens_on = Ipv4Addr::LOCALHOST;
    for io in [system.io(), sized] {
        assert!(bind(&system, io, &state, 0).unwrap().listener.local_addr().unwrap().ip().is_loopback());
    }
}

#[test]
fn links_refuse_the_name_bonjour_answers_to() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/net-unit-bonjour");
    let fs: Arc<dyn Fs> = Arc::new(HostFs::new(root).unwrap());
    let state = State::new(Settings::default());
    let system: Arc<dyn System> = Arc::new(HostSystem::default());
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    let server = Server::start(system, Arc::new(Storages::new(fs)), state, installer.clone(), 0).unwrap();
    let refused =
        || installer.check_links("http://kgb.local/a.cia").unwrap()[0].refused.clone().map(|fault| fault.failure);
    assert_eq!(refused(), None);
    *server.pool.context.host.locked() = Some("kgb.local".into());
    assert_eq!(refused(), Some(Failure::LinkToConsole));
    drop(server);
    installer.stop();
}
