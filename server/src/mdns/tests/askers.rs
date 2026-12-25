//! Who asks for the console, each in its own form.

use super::*;
use crate::net::dns::wire::{
    CLASS_IN, CLASS_TOP_BIT, HEADER_BYTES, RecordHead, TYPE_ANY, TYPE_NSEC, TYPE_PTR, TYPE_SRV, put_question,
    put_record, record_at,
};

const CONSOLE: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 50);
const TYPE_AAAA: u16 = 28;
/// The type Apple's systems ask beside an address.
const TYPE_HTTPS: u16 = 65;
const DIRECT: u16 = CLASS_IN | CLASS_TOP_BIT;
/// What `dig` sets: recursion and authentic data.
const DIG_FLAGS: u16 = 0x0120;
/// An EDNS record: the root name, OPT, 1,440 bytes.
const EDNS: [u8; 11] = [0, 0, 41, 5, 0xA0, 0, 0, 0, 0, 0, 0];
const HOST: &str = "kgb.local";

fn records() -> Records {
    Records::new(NAME, service(CONSOLE, 8080, true))
}

/// A query of `questions`: name, type, class.
fn asking(id: u16, flags: u16, questions: &[(&str, u16, u16)]) -> Vec<u8> {
    let mut packet = Vec::new();
    Header { id, flags, questions: questions.len() as u16, ..Header::default() }.put(&mut packet);
    questions.iter().for_each(|(name, kind, class)| put_question(&mut packet, name, *kind, *class));
    packet
}

/// `packet` with an EDNS record at its end.
fn with_edns(mut packet: Vec<u8>) -> Vec<u8> {
    packet[11] += 1;
    packet.extend(EDNS);
    packet
}

/// The first question whole, the others pointing at its name.
fn pointing(kinds: &[u16], class: u16) -> Vec<u8> {
    let mut packet = asking(0, 0, &[(HOST, kinds[0], class)]);
    for kind in &kinds[1..] {
        packet[5] += 1;
        packet.extend([0xC0, HEADER_BYTES as u8]);
        packet.extend([kind.to_be_bytes(), class.to_be_bytes()].concat());
    }
    packet
}

/// A browse that names an answer already known.
fn browsing(service: &str, known: &str) -> Vec<u8> {
    let mut packet = asking(0, 0, &[(service, TYPE_PTR, CLASS_IN)]);
    packet[7] = 1;
    let head = RecordHead { name: service, kind: TYPE_PTR, class: CLASS_IN, ttl_secs: 4500 };
    put_record(&mut packet, &head, |data| crate::net::dns::wire::put_name(data, known));
    packet
}

/// The types and data a reply's records hold.
fn told(packet: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let header = Header::read(packet).unwrap();
    let mut at = HEADER_BYTES;
    for _ in 0..header.questions {
        at = crate::net::dns::wire::question_at(packet, at).unwrap().end;
    }
    let mut told = Vec::new();
    for _ in 0..header.records() {
        let record = record_at(packet, at).unwrap();
        told.push((record.kind, record.data.to_vec()));
        at = record.end;
    }
    assert_eq!(at, packet.len(), "the counts are the reply's own");
    told
}

fn answer(packet: &[u8], is_legacy: bool) -> Option<records::Reply> {
    records().answer(packet, &Header::read(packet).unwrap(), is_legacy)
}

/// One asker's packet, and how it hears the answer.
struct Asker {
    who: &'static str,
    packet: Vec<u8>,
    is_legacy: bool,
    is_direct: bool,
}

/// The forms in which an address is asked for.
fn askers() -> Vec<Asker> {
    let form = |who, packet, is_legacy, is_direct| Asker { who, packet, is_legacy, is_direct };
    let apple = [TYPE_HTTPS, TYPE_AAAA, TYPE_A];
    vec![
        form("a Mac or an iPhone, first", with_edns(pointing(&apple, DIRECT)), false, true),
        form("a Mac or an iPhone, again", with_edns(pointing(&apple, CLASS_IN)), false, false),
        form("a PC with Windows", asking(0, 0, &[(HOST, TYPE_A, CLASS_IN)]), false, false),
        form("a PC with Avahi", pointing(&[TYPE_A, TYPE_AAAA], CLASS_IN), false, false),
        form("a phone with Android", asking(0x1F3A, 0x0100, &[("KGB.local", TYPE_A, CLASS_IN)]), true, true),
        form("dig", with_edns(asking(77, DIG_FLAGS, &[(HOST, TYPE_A, CLASS_IN)])), true, true),
        form("a console with this app", records().probe(), false, true),
        form("a console with another app", asking(0, 0, &[(HOST, TYPE_ANY, DIRECT)]), false, true),
        form("a console with ftpd", asking(0, 0, &[(HOST, TYPE_ANY, CLASS_IN)]), false, false),
    ]
}

#[test]
fn every_asker_gets_the_address_where_it_listens() {
    for Asker { who, packet, is_legacy, is_direct } in askers() {
        let reply = answer(&packet, is_legacy).unwrap_or_else(|| panic!("{who} is not answered"));
        assert_eq!(reply.is_unicast, is_direct, "{who}");
        assert!(told(&reply.packet).contains(&(TYPE_A, CONSOLE.octets().to_vec())), "{who}");
        let (asked, header) = (Header::read(&packet).unwrap(), Header::read(&reply.packet).unwrap());
        let echoed = if is_legacy { (asked.id, 1) } else { (0, 0) };
        assert_eq!((header.id, header.questions), echoed, "{who}");
    }
}

#[test]
fn an_asker_for_ipv6_alone_hears_that_there_is_none() {
    for (id, is_legacy) in [(0, false), (9, true)] {
        let reply = answer(&asking(id, 0, &[(HOST, TYPE_AAAA, CLASS_IN)]), is_legacy).unwrap();
        assert_eq!(told(&reply.packet).iter().map(|(kind, _)| *kind).collect::<Vec<_>>(), [TYPE_NSEC]);
    }
}

#[test]
fn a_file_manager_that_browses_finds_the_share_and_its_port() {
    let known = browsing("_webdav._tcp.local", "attic._webdav._tcp.local");
    let several = asking(0, 0, &[("_smb._tcp.local", TYPE_PTR, CLASS_IN), ("_webdav._tcp.local", TYPE_PTR, CLASS_IN)]);
    for packet in [known, several] {
        let told = told(&answer(&packet, false).unwrap().packet);
        let port = told.iter().find(|(kind, _)| *kind == TYPE_SRV).map(|(_, data)| data[4..6].to_vec());
        assert_eq!(port, Some(8080u16.to_be_bytes().to_vec()));
        assert!(told.contains(&(TYPE_A, CONSOLE.octets().to_vec())));
    }
    let services = answer(&asking(0, 0, &[("_services._dns-sd._udp.local", TYPE_PTR, CLASS_IN)]), false).unwrap();
    assert_eq!(told(&services.packet).len(), 2, "WebDAV and the web page");
}

/// 32 questions, the last 30 pointing at a long name.
fn swollen() -> Vec<u8> {
    let long = ["n".repeat(63).as_str(); 20].join(".");
    let mut packet = asking(3, 0, &[(HOST, TYPE_A, CLASS_IN), (&long, TYPE_A, CLASS_IN)]);
    let at = (HEADER_BYTES + HOST.len() + 2 + 4) as u8;
    for _ in 0..30 {
        packet[5] += 1;
        packet.extend([0xC0, at, 0, 1, 0, 1]);
    }
    packet
}

#[test]
fn a_reply_never_outgrows_one_packet() {
    let packet = swollen();
    assert!(packet.len() <= PACKET_BYTES, "{}", packet.len());
    assert!(answer(&packet, true).is_none(), "a name over 255 bytes damages the query");
    // The longest name allowed, and questions with no answer here.
    let long = [&["n".repeat(61).as_str(); 4].join("."), "local"].join(".");
    assert_eq!(long.len() + 2, 255);
    let asked = asking(3, 0, &[(&long, TYPE_A, CLASS_IN), (HOST, TYPE_A, CLASS_IN), ("other.local", TYPE_A, CLASS_IN)]);
    let reply = answer(&asked, true).unwrap().packet;
    let echoed = crate::net::dns::wire::question_at(&reply, HEADER_BYTES).unwrap();
    assert_eq!(Header::read(&reply).unwrap().questions, 1, "only what is answered is repeated");
    assert!(echoed.name.is(HOST) && told(&reply).len() == 1);
    // The longest name a rename reaches, and every record.
    let renamed = name(u32::MAX);
    let longest = Records::new(&renamed, service(CONSOLE, 8080, true));
    let own = ["_webdav._tcp.local", "_http._tcp.local"].map(|kind| format!("{renamed}.{kind}"));
    let mut most = vec![("_services._dns-sd._udp.local", TYPE_ANY, CLASS_IN); 14];
    most.extend(["_webdav._tcp.local", "_http._tcp.local"].map(|kind| (kind, TYPE_ANY, CLASS_IN)));
    most.extend((0..16).map(|at| (own[at % 2].as_str(), TYPE_ANY, CLASS_IN)));
    let asked = asking(3, 0, &most);
    let answer = |is_legacy| longest.answer(&asked, &Header::read(&asked).unwrap(), is_legacy);
    assert!(answer(true).is_none(), "one packet does not hold it");
    let length = answer(false).unwrap().packet.len();
    assert!((500..=PACKET_BYTES).contains(&length), "{length}");
}

#[test]
fn nothing_goes_direct_past_the_consoles_network() {
    let near = |own: [u8; 4], other: [u8; 4]| is_near(own.into(), other.into());
    assert!(near([192, 168, 1, 50], [192, 168, 1, 7]) && near([192, 168, 1, 50], [192, 168, 4, 7]));
    assert!(near([10, 0, 0, 5], [10, 9, 8, 7]) && near([172, 20, 1, 1], [172, 31, 9, 9]));
    assert!(near([169, 254, 3, 3], [169, 254, 200, 1]) && near([203, 0, 113, 9], [203, 0, 113, 200]));
    for other in [[8, 8, 8, 8], [10, 0, 0, 1], [192, 169, 1, 1], [224, 0, 0, 251], [255, 255, 255, 255]] {
        assert!(!near([192, 168, 1, 50], other), "{other:?}");
    }
    assert!(!near([172, 20, 1, 1], [172, 32, 0, 1]) && !near([203, 0, 113, 9], [203, 0, 114, 9]));

    let (state, host) = (State::new(crate::config::Settings::default()), Mutex::new(None));
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let publisher = Publisher::new(&state, &socket, service(CONSOLE, 80, true), GROUP, &host);
    let (friend, stranger) = (Ipv4Addr::new(192, 168, 1, 7), Ipv4Addr::new(203, 0, 113, 9));
    let to =
        |is_unicast, from, port| publisher.receiver(is_unicast, SocketAddrV4::new(from, port), port != GROUP.port());
    assert_eq!(to(true, friend, 51234), Some(SocketAddrV4::new(friend, 51234)));
    assert_eq!(to(true, friend, 5353), Some(SocketAddrV4::new(friend, 5353)));
    assert_eq!(to(false, friend, 5353), Some(GROUP));
    // It hears the group; that answer stays on the network.
    assert_eq!((to(true, stranger, 5353), to(true, stranger, 51234)), (Some(GROUP), None));
}

#[test]
fn a_flood_gets_a_few_replies_a_second_and_the_group_its_own() {
    let start = Instant::now();
    let mut budget = Budget { since: start, sent: [0; 2] };
    let mut taken = |is_to_group, at| (0..50).filter(|_| budget.takes(is_to_group, at)).count();
    assert_eq!((taken(false, start), taken(false, start + REPLY_WINDOW / 2)), (10, 0));
    assert_eq!(taken(true, start), 10, "those who listen to the group are not starved");
    assert_eq!(taken(false, start + REPLY_WINDOW), 10);

    let (state, host) = (State::new(crate::config::Settings::default()), Mutex::new(None));
    let (socket, asker) = (UdpSocket::bind("127.0.0.1:0").unwrap(), UdpSocket::bind("127.0.0.1:0").unwrap());
    let service = service(Ipv4Addr::new(127, 0, 0, 50), 80, true);
    let mut publisher = Publisher::new(&state, &socket, service, GROUP, &host);
    publisher.phase = Phase::Live { since: start, announced: ANNOUNCE_AT.len() };
    // Its second does not end while the test runs.
    publisher.budget.since = start + 1000 * REPLY_WINDOW;
    for _ in 0..PACKETS_PER_WAKE {
        asker.send_to(&query(HOST, TYPE_A, 5), socket.local_addr().unwrap()).unwrap();
    }
    publisher.hear(&mut [0; PACKET_BYTES]);
    assert_eq!(publisher.budget.sent, [10, 0]);
}
