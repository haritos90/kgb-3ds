//! Idle waits, stops and hang-ups of the network threads.

use std::io::Read;
use std::net::{Shutdown, TcpListener};
use std::sync::atomic::Ordering;
use std::time::Duration;

use server::platform::Worker;

use crate::fixture::{Fixture, wait_until};
use crate::waiting::{at_once, linger};

/// Past the first second, a connection waits lazily.
const PAST_BURST: Duration = Duration::from_millis(1300);

#[test]
fn a_stop_ends_the_idle_waits_and_frees_the_port() {
    let fixture = Fixture::new();
    let mut quiet = fixture.connect();
    assert_eq!(quiet.request("GET", "/:api/info", &[], b"").status, 200);
    linger(PAST_BURST);
    at_once(|| fixture.server.stop());
    assert!(TcpListener::bind(("0.0.0.0", fixture.server.port())).is_ok());
}

#[test]
fn a_halt_lets_every_thread_end_and_frees_the_port() {
    let fixture = Fixture::new();
    let mut quiet = fixture.connect();
    assert_eq!(quiet.request("GET", "/:api/info", &[], b"").status, 200);
    linger(PAST_BURST);
    at_once(|| fixture.server.halt());
    wait_until(|| fixture.server.has_stopped());
    assert!(TcpListener::bind(("0.0.0.0", fixture.server.port())).is_ok());
    let mut rest = Vec::new();
    quiet.input.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
}

#[test]
fn an_ending_app_starts_no_request_and_ends_those_begun() {
    let fixture = Fixture::new();
    let (mut kept, mut begun) = (fixture.connect(), fixture.connect());
    assert_eq!(kept.request("GET", "/:api/info", &[], b"").status, 200);
    begun.send(b"PUT /begun.txt HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\n\r\nab");
    wait_until(|| fixture.state.transfer_count() == 1);
    fixture.system.is_ending.store(true, Ordering::Release);
    // The new one first: the listener may then close.
    for (name, mut client) in [("new", fixture.connect()), ("kept", kept)] {
        assert!(client.try_request("MKCOL", "/late", &[], b"").is_none(), "{name}: answered");
        assert!(!fixture.root.join("late").exists(), "{name}: made");
    }
    begun.send(b"cd");
    assert_eq!(begun.response(false).status, 201);
    assert_eq!(std::fs::read(fixture.root.join("begun.txt")).unwrap(), b"abcd");
}

#[test]
fn a_quiet_keep_alive_client_is_still_heard() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
    linger(PAST_BURST);
    assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
}

#[test]
fn a_client_that_hangs_up_gets_no_reply() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
    client.input.get_ref().0.shutdown(Shutdown::Write).unwrap();
    let mut rest = Vec::new();
    client.input.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty(), "replied {}", String::from_utf8_lossy(&rest));
}

#[test]
fn workers_start_as_connections_come() {
    let fixture = Fixture::new();
    let workers =
        || fixture.system.started.lock().unwrap().iter().filter(|worker| **worker == Worker::Connection).count();
    assert_eq!(workers(), 1);
    let busy: Vec<_> = (0..3)
        .map(|n| {
            let mut client = fixture.connect();
            client.send(format!("PUT /busy{n} HTTP/1.1\r\nHost: x\r\nContent-Length: 999999\r\n\r\nx").as_bytes());
            client
        })
        .collect();
    wait_until(|| fixture.state.transfers().len() == 3);
    assert_eq!(workers(), 3);
    drop(busy);
}
