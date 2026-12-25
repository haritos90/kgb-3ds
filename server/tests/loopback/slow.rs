//! Slow and silent clients: the limits that free a worker.

use std::io::Read;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use server::host::HostSystem;
use server::http::Deadlines;
use server::net::Timeouts;
use server::net::waits::{Deadline, Wake};
use server::platform::Sockets;

use crate::fixture::{Client, Fixture, wait_until};

/// Short enough to keep a test quick.
const SHORT: Duration = Duration::from_millis(200);
/// Past the test client's wait for a reply.
const LONG: Duration = Duration::from_secs(30);
const WORKERS: usize = 6;
const MAX_WAITING: usize = 8;
/// A trickle sends a byte this often, this many times.
const TRICKLE_PAUSE: Duration = Duration::from_millis(20);
const TRICKLE_BYTES: usize = 200;
/// Far more than loopback sockets buffer.
const UNREAD_BYTES: u64 = 256 << 20;

fn timed(deadlines: Deadlines) -> Fixture {
    Fixture::timed(Timeouts { http: deadlines, ..Timeouts::default() })
}

/// Connections the server holds, waiting or served.
fn held(fixture: &Fixture) -> usize {
    fixture.state.connections() as usize
}

/// Keeps every worker on an upload one byte short.
fn occupy(fixture: &Fixture) -> Vec<Client> {
    let busy: Vec<_> = (0..WORKERS)
        .map(|n| {
            let mut client = fixture.connect();
            client.send(
                format!("PUT /busy{n} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: 2\r\n\r\nx")
                    .as_bytes(),
            );
            client
        })
        .collect();
    wait_until(|| fixture.state.transfers().len() == WORKERS);
    busy
}

#[test]
fn a_long_body_is_left_unread_and_the_connection_closed() {
    let fixture = Fixture::new();
    for request in ["GET /:api/info", "OPTIONS /", "DELETE /:api/part?path=/none"] {
        let mut client = fixture.connect();
        client.send(format!("{request} HTTP/1.1\r\nHost: x\r\nContent-Length: 4294967295\r\n\r\nabc").as_bytes());
        let answer = client.response(false);
        assert!(answer.status < 300 && answer.headers["connection"] == "close", "{request}: {}", answer.status);
    }
}

#[test]
fn a_slow_small_body_ends_at_its_deadline() {
    let fixture = timed(Deadlines { small_body: SHORT, ..Deadlines::default() });
    let mut client = fixture.connect();
    client.send(b"OPTIONS / HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\nonly ten b");
    let answer = client.response(false);
    assert_eq!((answer.status, answer.headers["connection"].as_str()), (200, "close"));
    assert_eq!(fixture.call("MKCOL", "/d", &[], b"").status, 201);
    let mut client = fixture.connect();
    client.send(b"PROPPATCH /d HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\n<D:propertyupdate");
    assert_eq!(client.response(false).status, 408);
}

#[test]
fn a_slow_sign_in_form_ends_at_a_small_bodys_deadline() {
    let fixture = timed(Deadlines { small_body: SHORT, ..Deadlines::default() });
    for path in ["/", "/:api/session"] {
        let mut client = fixture.connect();
        let kind = "Content-Type: application/x-www-form-urlencoded";
        client.send(format!("POST {path} HTTP/1.1\r\nHost: x\r\n{kind}\r\nContent-Length: 10\r\n\r\npin=4").as_bytes());
        assert_eq!(client.response(false).status, 408, "{path}");
    }
}

#[test]
fn a_slow_head_ends_at_its_deadline() {
    let fixture = timed(Deadlines { head: SHORT, ..Deadlines::default() });
    let mut client = fixture.connect();
    client.send(b"GET /:api/info HTTP/1.1\r\nHost: x\r\n");
    assert_eq!(client.response(false).status, 408);
}

#[test]
fn a_head_must_hurry_while_others_wait() {
    let fixture = timed(Deadlines { head: LONG, crowded_head: SHORT, ..Deadlines::default() });
    let mut busy = occupy(&fixture);
    let mut slow = fixture.connect();
    slow.send(b"GET /:api/info HTTP/1.1\r\n");
    wait_until(|| held(&fixture) == WORKERS + 1);
    let mut waiting = fixture.connect();
    waiting.send(b"GET /:api/info HTTP/1.1\r\nHost: x\r\n\r\n");
    wait_until(|| held(&fixture) == WORKERS + 2);
    busy[0].send(b"y");
    assert_eq!(busy[0].response(false).status, 201);
    assert_eq!(slow.response(false).status, 408);
    assert_eq!(waiting.response(false).status, 200);
}

#[test]
fn a_trickling_upload_ends_when_it_moves_too_little() {
    let fixture = timed(Deadlines { stall: SHORT, ..Deadlines::default() });
    let mut client = fixture.connect();
    client.send(b"PUT /trickle HTTP/1.1\r\nHost: x\r\nContent-Length: 1000000\r\n\r\n");
    let fd = client.input.get_ref().0.as_raw_fd();
    let is_answered = (0..TRICKLE_BYTES).any(|_| {
        client.send(b"x");
        std::thread::sleep(TRICKLE_PAUSE);
        HostSystem::default().readable(fd, Deadline::now(), Wake::Prompt).unwrap()
    });
    assert!(is_answered, "the upload kept its worker");
    assert_eq!(client.response(false).status, 408);
    wait_until(|| !fixture.root.join(".trickle.kgb-part").exists());
}

#[test]
fn a_connection_that_waits_too_long_is_turned_away() {
    let fixture = Fixture::timed(Timeouts { queue: SHORT, ..Timeouts::default() });
    let busy = occupy(&fixture);
    let mut late = fixture.connect();
    late.send(b"GET /:api/info HTTP/1.1\r\nHost: x\r\n\r\n");
    let refused = late.response(false);
    assert_eq!((refused.status, refused.headers["retry-after"].as_str()), (503, "1"));
    assert_eq!(held(&fixture), WORKERS);
    drop(busy);
}

#[test]
fn a_closing_connection_frees_its_worker_at_once() {
    let fixture = Fixture::timed(Timeouts { linger: LONG, ..Timeouts::default() });
    let closing: Vec<_> = (0..WORKERS)
        .map(|_| {
            let mut client = fixture.connect();
            assert_eq!(client.request("GET", "/:api/info", &[("Connection", "close")], b"").status, 200);
            client
        })
        .collect();
    wait_until(|| fixture.server.lingering() == WORKERS);
    assert_eq!(fixture.call("GET", "/:api/info", &[], b"").status, 200);
    drop(closing);
    wait_until(|| fixture.server.lingering() == 0);
}

#[test]
fn a_busy_reply_waits_for_its_client_to_read_it() {
    let fixture = Fixture::timed(Timeouts { linger: LONG, ..Timeouts::default() });
    let busy = occupy(&fixture);
    let waiting: Vec<_> = (0..MAX_WAITING).map(|_| fixture.connect()).collect();
    wait_until(|| held(&fixture) == WORKERS + MAX_WAITING);
    let mut turned = fixture.connect();
    assert_eq!(turned.response(false).status, 503);
    wait_until(|| fixture.server.lingering() == 1);
    drop(turned);
    wait_until(|| fixture.server.lingering() == 0);
    drop((busy, waiting));
}

#[test]
fn an_idle_kept_connection_closes_at_its_deadline() {
    let fixture = Fixture::timed(Timeouts { keep_alive: SHORT, ..Timeouts::default() });
    let mut client = fixture.connect();
    assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
    let started = Instant::now();
    let mut rest = Vec::new();
    client.input.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty() && started.elapsed() < LONG, "{rest:?}");
    wait_until(|| held(&fixture) == 0);
}

#[test]
fn a_download_whose_reader_stops_frees_its_worker() {
    let fixture = timed(Deadlines { stall: SHORT, ..Deadlines::default() });
    std::fs::File::create(fixture.root.join("big.bin")).unwrap().set_len(UNREAD_BYTES).unwrap();
    let mut client = fixture.connect();
    client.send(b"GET /big.bin HTTP/1.1\r\nHost: x\r\n\r\n");
    wait_until(|| fixture.state.transfers().len() == 1);
    wait_until(|| fixture.state.transfers().is_empty() && held(&fixture) == 0);
    assert!(fixture.state.sent_bytes() < UNREAD_BYTES, "sent {}", fixture.state.sent_bytes());
}

#[test]
fn a_chunked_body_that_stops_ends_at_its_deadline() {
    let fixture = timed(Deadlines { stall: SHORT, ..Deadlines::default() });
    for (path, cut) in [("/mid-chunk", "10\r\nabc"), ("/mid-size", "1"), ("/before-size", "")] {
        let mut client = fixture.connect();
        client.send(format!("PUT {path} HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n{cut}").as_bytes());
        assert_eq!(client.response(false).status, 408, "{path}");
    }
    wait_until(|| held(&fixture) == 0);
}

#[test]
fn a_body_asked_to_continue_that_never_comes_ends_at_its_deadline() {
    let fixture = timed(Deadlines { stall: SHORT, ..Deadlines::default() });
    let mut client = fixture.connect();
    client.send(b"PUT /waited HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 1000\r\n\r\n");
    assert_eq!(client.response(false).status, 100);
    assert_eq!(client.response(false).status, 408);
    wait_until(|| held(&fixture) == 0);
}
