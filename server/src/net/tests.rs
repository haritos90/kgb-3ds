//! The pool: its threads, its port and its Bonjour name.

use std::path::PathBuf;

use super::*;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem};
use crate::platform::{Fs, Pacing};
use crate::tests::waiting::{LONG, at_once};

mod shares;

#[test]
fn a_start_without_threads_fails_at_once() {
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
