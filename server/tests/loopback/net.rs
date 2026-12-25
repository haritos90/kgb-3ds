//! Idle waits, stops and hang-ups of the network threads.

use std::io::Read;
use std::net::{Shutdown, TcpListener};
use std::time::{Duration, Instant};

use server::net::waits::UNHEARD_TIMEOUT;
use server::platform::Worker;

use crate::fixture::{Fixture, wait_until};
use crate::waiting::{at_once, linger};

/// Past the first second, a connection waits lazily.
const PAST_BURST: Duration = Duration::from_millis(1300);
/// So small that no limit is passed unseen.
const FINE: Duration = Duration::from_millis(4);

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
fn a_quiet_keep_alive_client_is_still_heard() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
    linger(PAST_BURST);
    assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
}

#[test]
fn a_client_is_heard_by_its_first_bytes_whatever_they_are() {
    let hello = b"\x16\x03\x01\x00\xc8\x01\x00\x00\xc4\x03\x03".as_slice();
    let upload = b"PUT /long.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 999999\r\n\r\nx";
    for bytes in [hello, b"G", upload] {
        let fixture = Fixture::new();
        let mut client = fixture.connect();
        assert_eq!(silent_clients(&fixture, UNHEARD_TIMEOUT, |count, _| count > 0), 1);
        assert!(!fixture.state.take_heard(), "connected and silent");
        client.send(bytes);
        wait_until(|| fixture.state.take_heard());
        assert!(!fixture.state.take_heard(), "told once");
    }
}

/// Counts clients found silent as the held clock moves on.
fn silent_clients(fixture: &Fixture, step: Duration, done: impl Fn(u32, Instant) -> bool) -> u32 {
    let mut count = 0;
    wait_until(|| {
        let now = fixture.state.now() + step;
        fixture.state.hold_clock(Some(now));
        count += fixture.state.take_unheard();
        done(count, now)
    });
    count
}

#[test]
fn only_a_client_that_stays_and_says_nothing_counts_and_only_once() {
    let fixture = Fixture::new();
    drop(fixture.connect());
    let mut talker = fixture.connect();
    assert_eq!(talker.request("GET", "/:api/info", &[], b"").status, 200);
    wait_until(|| fixture.state.connections() == 1);
    let (_quiet, since) = (fixture.connect(), fixture.state.now());
    assert_eq!(silent_clients(&fixture, FINE, |count, _| count > 0), 1, "neither who left nor who asked");
    let counted = fixture.state.now();
    assert!(counted - since >= UNHEARD_TIMEOUT, "not before the limit");
    assert_eq!(silent_clients(&fixture, FINE, |_, now| now - counted >= UNHEARD_TIMEOUT * 2), 0, "one client is one");
    let _second = fixture.connect();
    assert_eq!(silent_clients(&fixture, UNHEARD_TIMEOUT, |count, _| count > 0), 1);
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
