//! The protocol and the worker pool under load.

use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lang::Language;
use server::config::Settings;
use server::host::HostSystem;
use server::message::Kind;

use crate::fixture::{Faulty, Fixture, wait_until};

#[test]
fn framing_expectations_and_keep_alive() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    client.send(b"PUT /chunk HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nExpect: 100-continue\r\n\r\n");
    assert_eq!(client.response(false).status, 100);
    client.send(b"3;ext=ok\r\nabc\r\n2\r\nde\r\n0\r\nX-Trailer: ignored\r\n\r\nGET /chunk HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(client.response(false).status, 201);
    assert_eq!(client.response(false).body, b"abcde");
    assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
    let mut client = fixture.connect();
    client.send(b"PUT /missing/x HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nExpect: 100-continue\r\n\r\n");
    assert_eq!(client.response(false).status, 409);
    let mut client = fixture.connect();
    client.send(b"PUT /large HTTP/1.1\r\nHost: x\r\nContent-Length: 4294967296\r\nExpect: 100-continue\r\n\r\n");
    assert_eq!(client.response(false).status, 413);
    let mut client = fixture.connect();
    client.send(b"GET /chunk HTTP/1.0\r\n\r\n");
    let response = client.response(false);
    assert_eq!(response.status, 200);
    assert_eq!(response.headers["connection"], "close");
    let mut client = fixture.connect();
    client.send(b"GET /chunk HTTP/1.0\r\nConnection: keep-alive\r\n\r\n");
    assert_eq!(client.response(false).status, 200);
    assert_eq!(client.request("GET", "/chunk", &[], b"").body, b"abcde");
    for raw in [
        "PUT /a HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
        "PUT /a HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "PUT /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\n\r\n",
    ] {
        let mut client = fixture.connect();
        client.send(raw.as_bytes());
        assert_eq!(client.response(false).status, 400);
    }
    let mut client = fixture.connect();
    client.send(format!("GET / HTTP/1.1\r\nHost: x\r\nX-Large: {}\r\n\r\n", "a".repeat(16384)).as_bytes());
    assert_eq!(client.response(false).status, 431);
}

#[test]
fn idle_reclamation_backlog_and_stop() {
    let fixture = Fixture::new();
    let mut idle = Vec::new();
    for _ in 0..6 {
        let mut client = fixture.connect();
        assert_eq!(client.request("GET", "/:api/info", &[], b"").status, 200);
        idle.push(client);
    }
    let start = Instant::now();
    assert_eq!(fixture.connect().request("GET", "/:api/info", &[], b"").status, 200);
    assert!(start.elapsed() < Duration::from_secs(2));
    drop(idle);
    wait_until(|| fixture.state.connections() == 0);
    let mut active = Vec::new();
    for n in 0..6 {
        let mut client = fixture.connect();
        client.send(format!("PUT /busy{n} HTTP/1.1\r\nHost: x\r\nContent-Length: 999999\r\n\r\nx").as_bytes());
        active.push(client);
    }
    wait_until(|| fixture.state.transfers().len() == 6);
    let waiting: Vec<_> = (0..8).map(|_| fixture.connect()).collect();
    wait_until(|| fixture.state.connections() == 14);
    let busy = fixture.connect().response(false);
    assert_eq!((busy.status, busy.headers["retry-after"].as_str()), (503, "1"));
    let start = Instant::now();
    fixture.server.stop();
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(fixture.state.listening().is_none());
    wait_until(|| fixture.state.connections() == 0);
    drop(active);
    drop(waiting);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_panicking_handler_leaves_the_server_answering() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(Faulty(fs)));
    // More panics than there are workers.
    for _ in 0..8 {
        let mut client = fixture.connect();
        client.send(b"GET /panic HTTP/1.1\r\nHost: x\r\n\r\n");
        let mut answer = Vec::new();
        let _ = client.input.read_to_end(&mut answer);
        assert!(answer.is_empty(), "the connection closes unanswered");
    }
    wait_until(|| fixture.state.connections() == 0);
    let state = fixture.state.clone();
    let holder = std::thread::spawn(move || {
        state.edit_settings(|_| panic!("poisons the settings"));
    });
    assert!(holder.join().is_err());
    assert_eq!(fixture.call("GET", "/:api/info", &[], b"").status, 200);
    assert_eq!(fixture.call("PUT", "/after.txt", &[], b"still serving").status, 201);
    let is_panic = |line: &&server::state::Line| {
        line.kind() == Kind::Error && line.text(Language::DEFAULT.locale()) == "PANIC request: a handler bug"
    };
    assert_eq!(fixture.state.with_log_since(0, |fresh| fresh.lines.filter(is_panic).count()), 8);
}

#[test]
fn http10_clients_get_streamed_replies_unframed() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("MKCOL", "/old", &[], b"").status, 201);
    assert_eq!(fixture.call("PUT", "/old/a.txt", &[], b"abc").status, 201);
    for request in ["GET /old HTTP/1.0\r\n\r\n", "PROPFIND /old HTTP/1.0\r\nDepth: 1\r\n\r\n"] {
        let mut client = fixture.connect();
        client.send(request.as_bytes());
        let mut raw = Vec::new();
        client.input.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8(raw).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        assert!(head.contains("Connection: close") && !head.contains("Transfer-Encoding"), "{head}");
        assert!(body.contains("a.txt") && body.ends_with(['}', '>']), "{body}");
    }
}

#[test]
fn replies_carry_a_date_and_http11_heads_a_host() {
    let fixture = Fixture::new();
    let info = fixture.call("GET", "/:api/info", &[], b"");
    assert!(info.headers["date"].ends_with(" GMT"), "{:?}", info.headers);
    let mut client = fixture.connect();
    client.send(b"GET /:api/info HTTP/1.1\r\n\r\n");
    assert_eq!(client.response(false).status, 400);
    let mut client = fixture.connect();
    client.send(b"GET /:api/info HTTP/1.0\r\n\r\n");
    assert_eq!(client.response(false).status, 200);
}
