//! Whom a device's name is asked of, on simulated time.

use super::*;

/// Past every wait between two questions.
const STEPS: u32 = 10;
/// Tells that every packet sent before it has arrived.
const END: &[u8] = b"end";

/// Sockets of a publisher, its group and a DNS server.
struct Wires {
    state: Arc<State>,
    own: UdpSocket,
    group: UdpSocket,
    dns: UdpSocket,
    host: Mutex<Option<String>>,
}

fn wire() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_read_timeout(Some(PATIENCE)).unwrap();
    socket
}

fn address(socket: &UdpSocket) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::LOCALHOST, socket.local_addr().unwrap().port())
}

impl Wires {
    fn new() -> Wires {
        let state = State::new(crate::config::Settings::default());
        Wires { state, own: wire(), group: wire(), dns: wire(), host: Mutex::default() }
    }

    /// A named publisher that just met `DEVICE`, and its time.
    fn meeting(&self) -> (Publisher<'_>, Instant) {
        let service = service(Ipv4Addr::new(127, 0, 0, 50), 8080, true);
        let mut publisher = Publisher::new(&self.state, &self.own, service, address(&self.group), &self.host);
        publisher.dns = vec![address(&self.dns)];
        let mut now = Instant::now();
        while !matches!(publisher.phase, Phase::Live { .. }) {
            now += PROBE_GAP;
            publisher.advance(now);
        }
        self.state.seen(DEVICE.into());
        (publisher, now.max(Instant::now()))
    }

    /// The questions sent to `socket` since the last look.
    fn asked(&self, socket: &UdpSocket) -> Vec<Vec<u8>> {
        self.own.send_to(END, address(socket)).unwrap();
        let mut buffer = [0u8; 1500];
        let mut next = || socket.recv_from(&mut buffer).map(|(n, _)| buffer[..n].to_vec()).unwrap();
        std::iter::from_fn(|| Some(next()).filter(|packet| packet != END))
            .filter(|packet| is_question(packet))
            .collect()
    }

    /// Lets `publisher` hear one packet from `socket`.
    fn answer(&self, publisher: &mut Publisher, socket: &UdpSocket, packet: &[u8]) {
        socket.send_to(packet, address(&self.own)).unwrap();
        self.own.peek_from(&mut [0]).unwrap();
        self.own.set_nonblocking(true).unwrap();
        publisher.hear(&mut [0; PACKET_BYTES]);
        self.own.set_nonblocking(false).unwrap();
    }

    fn name(&self) -> String {
        self.state.with_devices(|devices| devices[0].name().to_string())
    }
}

/// Runs the timers of `publisher`; the time after them.
fn go_on(publisher: &mut Publisher, now: Instant) -> Instant {
    (1..=STEPS).for_each(|step| publisher.advance(now + NAME_QUESTION_GAP * step));
    now + NAME_QUESTION_GAP * STEPS
}

#[test]
fn a_named_device_is_asked_for_no_more() {
    let wires = Wires::new();
    let (mut publisher, now) = wires.meeting();
    publisher.advance(now);
    assert_eq!(wires.asked(&wires.group), [reverse_question(0, 0, DEVICE)]);
    let answer = reverse_response("20.1.168.192.in-addr.arpa", "Spare-Phone.local");
    wires.answer(&mut publisher, &wires.group, &answer);
    assert_eq!(wires.name(), "Spare-Phone");
    go_on(&mut publisher, now);
    assert!(wires.asked(&wires.group).is_empty() && wires.asked(&wires.dns).is_empty());
}

#[test]
fn no_answer_leaves_the_device_nameless_after_three_questions_and_one_to_dns() {
    let wires = Wires::new();
    let (mut publisher, now) = wires.meeting();
    let now = go_on(&mut publisher, now);
    assert_eq!((wires.asked(&wires.group).len(), wires.asked(&wires.dns).len()), (3, 1));
    go_on(&mut publisher, now);
    assert!(wires.asked(&wires.group).is_empty() && wires.asked(&wires.dns).is_empty());
    assert_eq!(wires.name(), "");
}

#[test]
fn a_name_from_dns_ends_the_questions() {
    let wires = Wires::new();
    let (mut publisher, now) = wires.meeting();
    let now = go_on(&mut publisher, now);
    let answer = reverse_response("20.1.168.192.in-addr.arpa", "router.home");
    wires.answer(&mut publisher, &wires.dns, &answer);
    assert_eq!((wires.name().as_str(), wires.asked(&wires.dns).len()), ("router", 1));
    go_on(&mut publisher, now);
    assert!(wires.asked(&wires.dns).is_empty());
}
