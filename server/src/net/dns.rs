//! DNS: a host's IPv4 addresses, asked over the poller.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use self::wire::{
    ASK_RECURSION, CLASS_IN, HEADER_BYTES, Header, MAX_LABEL_BYTES, RESULT_MASK, TYPE_A, TYPE_PTR, put_question,
    question_at, record_at,
};
use super::udp::{Datagram, Datagrams};
use super::waits::{Deadline, Watch};
use crate::bytes::u32_le;
use crate::failure::{self, Fault};
use crate::platform::Wire;

pub mod wire;

pub const PORT: u16 = 53;
const NO_SUCH_NAME: u16 = 3;
const ADDRESS_BYTES: usize = 4;
/// One entry of the console's DNS table: family, address, padding.
const TABLE_ENTRY_BYTES: usize = 20;
/// Where the address starts in a table entry.
const TABLE_ADDRESS_AT: usize = 4;
const FAMILY_INET: u32 = 2;

/// The question for `host`'s A records; none for bad names.
pub fn question(id: u16, host: &str) -> Option<Vec<u8>> {
    let host = host.trim_end_matches('.');
    let is_valid = host.split('.').all(|label| !label.is_empty() && label.len() <= MAX_LABEL_BYTES && label.is_ascii());
    if !is_valid {
        return None;
    }
    let mut packet = Vec::with_capacity(HEADER_BYTES + host.len() + 6);
    Header { id, flags: ASK_RECURSION, questions: 1, ..Header::default() }.put(&mut packet);
    put_question(&mut packet, host, TYPE_A, CLASS_IN);
    Some(packet)
}

/// Room for a reverse question.
const REVERSE_QUESTION_BYTES: usize = 48;

/// The question for the name of the host at `ip`.
pub fn reverse_question(id: u16, flags: u16, ip: Ipv4Addr) -> Vec<u8> {
    let [first, second, third, fourth] = ip.octets();
    let mut packet = Vec::with_capacity(REVERSE_QUESTION_BYTES);
    Header { id, flags, questions: 1, ..Header::default() }.put(&mut packet);
    put_question(&mut packet, &format!("{fourth}.{third}.{second}.{first}.in-addr.arpa"), TYPE_PTR, CLASS_IN);
    packet
}

/// What a reply says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Addresses(Vec<Ipv4Addr>),
    /// The name has no IPv4 address.
    Missing,
    /// The server failed with this result code.
    Failed(u16),
    /// A packet meant for another question.
    Unrelated,
}

/// Reads the reply to question `id`.
pub fn read(packet: &[u8], id: u16) -> Reply {
    let Some(header) = Header::read(packet).filter(|h| h.id == id && h.is_response()) else { return Reply::Unrelated };
    match header.flags & RESULT_MASK {
        0 => {}
        NO_SUCH_NAME => return Reply::Missing,
        code => return Reply::Failed(code),
    }
    let addresses = answers(packet, &header).unwrap_or_default();
    if addresses.is_empty() { Reply::Missing } else { Reply::Addresses(addresses) }
}

/// The A records among the answers.
fn answers(packet: &[u8], header: &Header) -> Option<Vec<Ipv4Addr>> {
    let mut at = HEADER_BYTES;
    for _ in 0..header.questions {
        at = question_at(packet, at)?.end;
    }
    let mut found = Vec::new();
    for _ in 0..header.answers {
        let record = record_at(packet, at)?;
        if let Ok(octets) = <[u8; ADDRESS_BYTES]>::try_from(record.data)
            && record.kind == TYPE_A
            && record.class == CLASS_IN
        {
            found.push(Ipv4Addr::from(octets));
        }
        at = record.end;
    }
    Some(found)
}

/// The IPv4 servers in the console's DNS table, each once.
pub fn servers(table: &[u8]) -> Vec<Ipv4Addr> {
    let mut found: Vec<Ipv4Addr> = Vec::new();
    for entry in table.as_chunks::<TABLE_ENTRY_BYTES>().0 {
        let family = u32_le(entry, 0);
        let address = entry[TABLE_ADDRESS_AT..].first_chunk::<ADDRESS_BYTES>().map(|octets| Ipv4Addr::from(*octets));
        let usable =
            address.filter(|ipv4| family == Some(FAMILY_INET) && !ipv4.is_unspecified() && !ipv4.is_broadcast());
        if let Some(address) = usable
            && !found.contains(&address)
        {
            found.push(address);
        }
    }
    found
}

/// Why a lookup found no address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The console names no DNS server.
    NoServer,
    /// The name has no IPv4 address.
    NotFound,
    /// No server answered in time.
    NoReply,
    /// A server failed with this result code.
    Refused(u16),
    /// The socket failed.
    Socket(Fault),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Failure {
        Failure::Socket(Fault::of_io(&error))
    }
}

impl Failure {
    /// The failure a person reads.
    pub fn fault(&self) -> Fault {
        match self {
            Failure::NoServer => failure::Failure::NoDnsServer.into(),
            Failure::NotFound => failure::Failure::HostNotFound.into(),
            Failure::NoReply => failure::Failure::NoDnsReply.into(),
            Failure::Refused(code) => Fault { failure: failure::Failure::DnsRefused, detail: Some(code.to_string()) },
            Failure::Socket(fault) => fault.clone(),
        }
    }
}

/// Asks every server at once; the first answer counts.
pub fn lookup(
    datagrams: &mut Datagrams,
    servers: &[SocketAddrV4],
    host: &str,
    until: Deadline,
) -> Result<Vec<Ipv4Addr>, Failure> {
    if servers.is_empty() {
        return Err(Failure::NoServer);
    }
    let mut id = [0u8; 2];
    datagrams.system.random(&mut id);
    let id = u16::from_be_bytes(id);
    let asked = question(id, host).ok_or(Failure::NotFound)?;
    for server in servers {
        datagrams.socket.send_to(&asked, server)?;
    }
    let mut failed = None;
    while let Some(Datagram { size, from }) = datagrams.next(until)? {
        if !servers.iter().any(|server| SocketAddr::V4(*server) == from) {
            continue;
        }
        match read(&datagrams.buffer[..size], id) {
            Reply::Addresses(found) => return Ok(found),
            Reply::Missing => return Err(Failure::NotFound),
            Reply::Failed(code) => failed = Some(code),
            Reply::Unrelated => {}
        }
    }
    Err(failed.map_or(Failure::NoReply, Failure::Refused))
}

/// Addresses for one job; each host is asked once.
pub struct Names<'a> {
    system: &'a dyn Wire,
    servers: Vec<SocketAddrV4>,
    /// How long one lookup may wait.
    timeout: Duration,
    found: Vec<(String, Vec<Ipv4Addr>)>,
}

impl<'a> Names<'a> {
    pub fn new(system: &'a dyn Wire, servers: Vec<SocketAddrV4>, timeout: Duration) -> Names<'a> {
        Names { system, servers, timeout, found: Vec::new() }
    }

    /// `host`'s addresses, heeding `watch`; a failed lookup is tried again.
    pub fn addresses(&mut self, host: &str, watch: &Watch<'_>) -> Result<&[Ipv4Addr], Failure> {
        if let Some(at) = self.found.iter().position(|(name, _)| name == host) {
            return Ok(&self.found[at].1);
        }
        let found = if let Ok(address) = host.parse::<Ipv4Addr>() {
            vec![address]
        } else {
            lookup(&mut Datagrams::open(self.system, watch)?, &self.servers, host, Deadline::after(self.timeout))?
        };
        let at = self.found.len();
        self.found.push((host.to_string(), found));
        Ok(&self.found[at].1)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::fd::AsRawFd;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::host::HostSystem;
    use crate::net::udp::tests::stand_in;
    use crate::net::waits::{LINK_HEAD_TIMEOUT, Wake};
    use crate::platform::Sockets;
    use crate::tests::waiting::{LONG, at_once, wait_some};

    const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
    const GITHUB: Ipv4Addr = Ipv4Addr::new(140, 82, 121, 4);

    /// An answer to `question` with a CNAME, then `addresses`.
    pub fn answer(question: &[u8], code: u16, addresses: &[Ipv4Addr]) -> Vec<u8> {
        let mut packet = question.to_vec();
        packet[2..4].copy_from_slice(&(0x8180 | code).to_be_bytes());
        packet[6..8].copy_from_slice(&(addresses.len() as u16 + 1).to_be_bytes());
        packet.extend([0xC0, 0x0C, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xC0, 0x0C]);
        for address in addresses {
            packet.extend([0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
            packet.extend(address.octets());
        }
        packet
    }

    #[test]
    fn the_question_spells_the_name_in_labels() {
        let packet = question(0x1234, "pool.ntp.org.").unwrap();
        let mut expected = vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 4];
        expected.extend(b"pool\x03ntp\x03org\x00\x00\x01\x00\x01");
        assert_eq!(packet, expected);
        assert!(question(1, "a..b").is_none() && question(1, "").is_none());
        assert!(question(1, &"x".repeat(64)).is_none() && question(1, &"x".repeat(63)).is_some());
    }

    #[test]
    fn answers_give_their_addresses() {
        let asked = question(7, "pool.ntp.org").unwrap();
        let two = [Ipv4Addr::new(162, 159, 200, 1), LOCAL];
        assert_eq!(read(&answer(&asked, 0, &two), 7), Reply::Addresses(two.to_vec()));
        assert_eq!(read(&answer(&asked, 0, &two), 8), Reply::Unrelated);
        assert_eq!(read(&asked, 7), Reply::Unrelated);
        assert_eq!(read(&answer(&asked, 3, &[]), 7), Reply::Missing);
        assert_eq!(read(&answer(&asked, 2, &[]), 7), Reply::Failed(2));
        assert_eq!(read(&answer(&asked, 0, &[]), 7), Reply::Missing);
        let cut = answer(&asked, 0, &two);
        assert_eq!(read(&cut[..cut.len() - 2], 7), Reply::Missing);
        assert_eq!(read(&cut[..3], 7), Reply::Unrelated);
    }

    #[test]
    fn the_console_table_gives_its_ipv4_servers_once() {
        let entry = |family: u32, address: [u8; 4]| {
            let mut bytes = family.to_le_bytes().to_vec();
            bytes.extend(address);
            bytes.extend([0; 12]);
            bytes
        };
        let mut table: Vec<u8> = [
            entry(2, [192, 168, 1, 1]),
            entry(2, [0, 0, 0, 0]),
            entry(23, [1, 1, 1, 1]),
            entry(2, [9, 9, 9, 9]),
            entry(2, [192, 168, 1, 1]),
            entry(2, [255, 255, 255, 255]),
        ]
        .concat();
        table.resize(336, 0);
        assert_eq!(servers(&table), [Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(9, 9, 9, 9)]);
        assert!(servers(&[]).is_empty() && servers(&table[..19]).is_empty());
    }

    /// A stand-in DNS server and how often it was asked.
    struct Counted {
        server: SocketAddrV4,
        asked: Arc<AtomicUsize>,
    }

    /// DNS answering every question with `code` and `addresses`.
    fn counted(code: u16, addresses: &'static [Ipv4Addr]) -> Counted {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let server = stand_in(move |question| {
            count.fetch_add(1, Ordering::Relaxed);
            Some(answer(question, code, addresses))
        });
        Counted { server, asked }
    }

    fn ask(servers: &[SocketAddrV4], host: &str) -> Result<Vec<Ipv4Addr>, Failure> {
        ask_within(LONG, servers, host)
    }

    fn ask_within(limit: Duration, servers: &[SocketAddrV4], host: &str) -> Result<Vec<Ipv4Addr>, Failure> {
        let (system, watch) = (HostSystem::default(), calm());
        lookup(&mut Datagrams::open(&system, &watch).unwrap(), servers, host, Deadline::after(limit))
    }

    /// A watch that ends no lookup here.
    fn calm() -> Watch<'static> {
        Watch::new(&|| false, LINK_HEAD_TIMEOUT)
    }

    #[test]
    fn a_cancel_or_its_time_ends_a_lookup_however_much_is_said() {
        let system = HostSystem::default();
        // Every answer is for another question.
        let chatty = stand_in(|question| Some(answer(&question[1..], 0, &[GITHUB])));
        let cancelled = Failure::Socket(Fault::cancelled());
        let (stop, late) = (Watch::new(&|| true, LINK_HEAD_TIMEOUT), Watch::new(&|| false, Duration::ZERO));
        for (watch, ended) in [(&stop, cancelled), (&late, Failure::NoReply)] {
            let mut names = Names::new(&system, vec![chatty], LINK_HEAD_TIMEOUT);
            assert_eq!(names.addresses("github.com", watch), Err(ended));
        }
        let (watch, line) = (calm(), stand_in(|asked| Some(asked.to_vec())));
        let mut heard = Datagrams::open(&system, &watch).unwrap();
        heard.socket.send_to(b"first", line).unwrap();
        heard.socket.send_to(b"second", line).unwrap();
        assert!(heard.next(Deadline::after(LINK_HEAD_TIMEOUT)).unwrap().is_some());
        assert!(system.readable(heard.socket.as_raw_fd(), Deadline::after(LINK_HEAD_TIMEOUT), Wake::Prompt).unwrap());
        assert!(heard.next(Deadline::now()).unwrap().is_none(), "time is up with one still waiting");
    }

    #[test]
    fn a_lookup_takes_the_first_answer() {
        let silent = stand_in(|_| None);
        let named = counted(0, &[GITHUB, LOCAL]);
        assert_eq!(ask(&[silent, named.server], "github.com"), Ok(vec![GITHUB, LOCAL]));
        assert_eq!(named.asked.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_lookup_names_why_it_found_nothing() {
        let missing = counted(3, &[]).server;
        assert_eq!(ask(&[], "github.com"), Err(Failure::NoServer));
        assert_eq!(ask(&[missing], "github.com"), Err(Failure::NotFound));
        assert_eq!(ask(&[missing], "a..b"), Err(Failure::NotFound));
        let (failing, silent) = (counted(2, &[]).server, stand_in(|_| None));
        // One server may still answer: the refusal is told last.
        let mut limits = (5..).map(|doubled| Duration::from_millis(1 << doubled));
        let refused = || {
            let told = ask_within(limits.next().unwrap(), &[failing, silent], "github.com");
            Some(told).filter(|told| *told != Err(Failure::NoReply))
        };
        assert_eq!(wait_some(refused, "the refusal"), Err(Failure::Refused(2)));
        let late = || ask_within(Duration::from_millis(50), &[silent], "github.com");
        assert_eq!(at_once(late), Err(Failure::NoReply));
    }

    #[test]
    fn names_are_asked_once_per_job() {
        let system = HostSystem::default();
        let named = counted(0, &[GITHUB]);
        let mut names = Names::new(&system, vec![named.server], LONG);
        assert_eq!(names.addresses("github.com", &calm()), Ok(&[GITHUB][..]));
        assert_eq!(names.addresses("github.com", &calm()), Ok(&[GITHUB][..]));
        assert_eq!(names.addresses("192.168.1.1", &calm()), Ok(&[Ipv4Addr::new(192, 168, 1, 1)][..]));
        assert_eq!(named.asked.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn failed_names_are_asked_again() {
        let system = HostSystem::default();
        let missing = counted(3, &[]);
        let mut names = Names::new(&system, vec![missing.server], LONG);
        assert_eq!(names.addresses("github.com", &calm()), Err(Failure::NotFound));
        assert_eq!(names.addresses("github.com", &calm()), Err(Failure::NotFound));
        assert_eq!(missing.asked.load(Ordering::Relaxed), 2);
        assert_eq!(Names::new(&system, Vec::new(), LONG).addresses("github.com", &calm()), Err(Failure::NoServer));
    }

    #[test]
    fn failures_have_their_rows() {
        let down = Fault::of_io(&io::Error::from(io::ErrorKind::ConnectionReset));
        let failures = [
            Failure::NoServer,
            Failure::NotFound,
            Failure::NoReply,
            Failure::Refused(2),
            Failure::Socket(down.clone()),
        ];
        let rows = [
            failure::Failure::NoDnsServer.into(),
            failure::Failure::HostNotFound.into(),
            failure::Failure::NoDnsReply.into(),
            Fault { failure: failure::Failure::DnsRefused, detail: Some("2".into()) },
            down,
        ];
        assert_eq!(failures.map(|failure| failure.fault()), rows);
    }
}
