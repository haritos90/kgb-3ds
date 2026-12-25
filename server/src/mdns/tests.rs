//! The Bonjour responder against local stand-ins.

use super::records::fixture::{query, reverse_response, service};
use super::*;
use crate::net::dns::wire::TYPE_A;
use crate::net::udp::tests::stand_in;
use crate::net::waits::STOP_TIMEOUT;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

mod askers;

/// Whether `packet` asks one question and holds no records.
fn is_question(packet: &[u8]) -> bool {
    Header::read(packet).is_some_and(|h| h.questions == 1 && h.answers == 0 && h.authorities == 0)
}

struct Running {
    responder: Responder,
    port: u16,
    group: UdpSocket,
    host: Arc<Mutex<Option<String>>>,
    state: Arc<State>,
}

fn running_with(dns: Vec<SocketAddrV4>) -> Running {
    let system: Arc<dyn System> = Arc::new(crate::host::HostSystem::default());
    let state = State::new(crate::config::Settings::default());
    let group = UdpSocket::bind("127.0.0.1:0").unwrap();
    group.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let target = SocketAddrV4::new(Ipv4Addr::LOCALHOST, group.local_addr().unwrap().port());
    let host = Arc::new(Mutex::new(None));
    // On the askers' network, so that they are answered directly.
    let service = service(Ipv4Addr::new(127, 0, 0, 50), 8080, true);
    // Port 0 stays bound, so no other test takes it.
    let responder = Responder::start(&system, state.clone(), service, 0, target, host.clone(), dns).unwrap();
    let port = responder.port();
    Running { responder, port, group, host, state }
}

fn running() -> Running {
    running_with(Vec::new())
}

const DEVICE: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);

/// A live responder that has just met `DEVICE`.
fn meeting() -> Running {
    let running = running();
    settle(&running.host, "kgb.local");
    running.state.seen(DEVICE.into());
    running
}

fn device_name(running: &Running) -> String {
    running.state.with_devices(|devices| devices[0].name().to_string())
}

/// Waits until the responder has handled what was sent before.
fn sync(running: &Running) {
    let client = UdpSocket::bind("127.0.0.1:0").unwrap();
    client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    client.send_to(&query("kgb.local", TYPE_A, 5), ("127.0.0.1", running.port)).unwrap();
    client.recv_from(&mut [0u8; 1500]).unwrap();
}

fn send(running: &Running, packet: &[u8]) {
    UdpSocket::bind("127.0.0.1:0").unwrap().send_to(packet, ("127.0.0.1", running.port)).unwrap();
}

/// The names the responder asks for, within `wait`.
fn asked(group: &UdpSocket, wait: Duration) -> Vec<Vec<u8>> {
    group.set_read_timeout(Some(wait)).unwrap();
    let mut buffer = [0u8; 1500];
    let mut found = Vec::new();
    while let Ok((n, _)) = group.recv_from(&mut buffer) {
        if is_question(&buffer[..n]) {
            found.push(buffer[..n].to_vec());
        }
    }
    found
}

fn settle(host: &Mutex<Option<String>>, want: &str) {
    let start = Instant::now();
    while host.lock().unwrap().as_deref() != Some(want) {
        assert!(start.elapsed() < Duration::from_secs(5), "{want} not claimed");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_halt_returns_at_once_and_the_responder_ends_soon() {
    let running = running();
    settle(&running.host, "kgb.local");
    let started = Instant::now();
    running.responder.halt();
    assert!(started.elapsed() < Duration::from_millis(50));
    while !running.responder.has_stopped() {
        assert!(started.elapsed() < STOP_TIMEOUT, "still running");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_responder_wakes_only_for_its_timers() {
    let since = Instant::now();
    let (at, live) = (|seconds| since + Duration::from_secs(seconds), |announced| Phase::Live { since, announced });
    assert_eq!(live(0).next_wake(since), since);
    assert_eq!(live(2).next_wake(at(2)), at(3));
    assert_eq!(live(3).next_wake(at(5)), at(5) + NAME_QUESTION_GAP);
    assert_eq!(Phase::Probing { sent: 1, next: since + PROBE_GAP }.next_wake(since), since + PROBE_GAP);
}

#[test]
fn responder_probes_then_replies_over_udp() {
    let running = running();
    let mut buffer = [0u8; 1500];
    let (n, _) = running.group.recv_from(&mut buffer).unwrap();
    assert_eq!(Header::read(&buffer[..n]).map(|h| h.authorities), Some(1));
    settle(&running.host, "kgb.local");
    let client = UdpSocket::bind("127.0.0.1:0").unwrap();
    client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    client.send_to(&query("kgb.local", TYPE_A, 9), ("127.0.0.1", running.port)).unwrap();
    let (n, _) = client.recv_from(&mut buffer).unwrap();
    assert_eq!(Header::read(&buffer[..n]).map(|h| h.id), Some(9));
}

#[test]
fn responder_renames_on_conflict() {
    let running = running();
    let mut buffer = [0u8; 1500];
    running.group.recv_from(&mut buffer).unwrap();
    let other = Records::new(NAME, service(Ipv4Addr::new(192, 168, 1, 77), 80, false));
    let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
    peer.send_to(&other.announcement(None), ("127.0.0.1", running.port)).unwrap();
    settle(&running.host, "kgb-2.local");
}

#[test]
fn a_device_keeps_the_name_that_answers_its_question() {
    let running = meeting();
    let question = asked(&running.group, Duration::from_millis(1500)).remove(0);
    assert_eq!(question, reverse_question(0, 0, DEVICE));
    send(&running, &reverse_response("20.1.168.192.in-addr.arpa", "Spare-Phone.local"));
    sync(&running);
    assert_eq!(device_name(&running), "Spare-Phone");
    assert!(asked(&running.group, Duration::from_millis(2500)).is_empty());
}

#[test]
fn wrong_oversized_or_odd_answers_are_ignored() {
    let running = meeting();
    asked(&running.group, Duration::from_millis(500));
    let long = format!("{}.local", "n".repeat(64));
    for (reverse, target) in [
        ("21.1.168.192.in-addr.arpa", "other.local"),
        ("020.1.168.192.in-addr.arpa", "padded.local"),
        ("20.1.168.192.in-addr.arpa", long.as_str()),
        ("20.1.168.192.in-addr.arpa", "bell\u{7}.local"),
        ("20.1.168.192.in-addr.arpa", "local"),
        ("20.1.168.192.ip6.arpa", "other.local"),
    ] {
        send(&running, &reverse_response(reverse, target));
    }
    let mut not_a_response = reverse_response("20.1.168.192.in-addr.arpa", "query.local");
    not_a_response[2] = 0;
    send(&running, &not_a_response);
    send(&running, &[0xFF; 40]);
    sync(&running);
    assert_eq!(device_name(&running), "");
}

/// A DNS server naming `DEVICE` `target`, counting questions.
fn name_server(target: &'static str) -> (SocketAddrV4, Arc<AtomicUsize>) {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let server = stand_in(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        Some(reverse_response("20.1.168.192.in-addr.arpa", target))
    });
    (server, asked)
}

/// Waits until the device has a name.
fn named(running: &Running) -> String {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) && device_name(running).is_empty() {
        std::thread::sleep(Duration::from_millis(20));
    }
    device_name(running)
}

#[test]
fn the_dns_server_names_a_device_once_bonjour_is_silent() {
    let (server, asked) = name_server("router.home");
    let running = running_with(vec![server]);
    settle(&running.host, "kgb.local");
    running.state.seen(DEVICE.into());
    assert_eq!(named(&running), "router");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(asked.load(Ordering::Relaxed), 1);
}

#[test]
fn a_silent_dns_server_is_asked_only_once() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let server = stand_in(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        None
    });
    let running = running_with(vec![server]);
    settle(&running.host, "kgb.local");
    running.state.seen(DEVICE.into());
    let start = Instant::now();
    while asked.load(Ordering::Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(8), "DNS never asked");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(2000));
    assert_eq!((asked.load(Ordering::Relaxed), device_name(&running).as_str()), (1, ""));
}

#[test]
fn no_answer_leaves_the_device_nameless_after_three_questions() {
    let running = meeting();
    assert_eq!(asked(&running.group, Duration::from_millis(3500)).len(), 3);
    assert_eq!(device_name(&running), "");
}
