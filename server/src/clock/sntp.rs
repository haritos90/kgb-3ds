//! Network time over UDP, waiting in the poller.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Instant;

use super::ntp;
use crate::failure::{Failure as Row, Fault};
use crate::net::dns;
use crate::net::udp::{Datagram, Datagrams};
use crate::net::waits::{
    CLOCK_CHECK_TIMEOUT, CLOCK_LOOKUP_TIMEOUT, CLOCK_SERVER_TIMEOUT, Deadline, Waited, Watch, never,
};
use crate::platform::Wire;
use crate::state::Note;

/// The NTP pool that is asked.
pub const HOST: &str = "pool.ntp.org";

/// Where the check asks; tests point it at stand-ins.
pub struct Target<'a> {
    pub dns: &'a [SocketAddrV4],
    pub host: &'a str,
    pub ntp_port: u16,
}

/// Network time as one reply gave it.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// UTC in milliseconds since 2000, when `at` was taken.
    pub utc: i64,
    pub at: Instant,
    pub server: Ipv4Addr,
}

/// Why a check found no time.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    NoDnsServer,
    /// The name has no address.
    NotFound(String),
    /// Nothing came back in time; names who stayed silent.
    NoReply(String),
    /// The server refused its time; its kiss code.
    Refused(String),
    /// The server's own clock is unset.
    Unsynchronized,
    /// The socket or the lookup failed.
    Failed(Fault),
}

impl Failure {
    /// The failure row a person reads, with what was seen.
    pub fn fault(&self) -> Fault {
        let seen = |failure, detail: &str| Fault { failure, detail: Some(detail.into()) };
        match self {
            Failure::NoDnsServer => Row::NoDnsServer.into(),
            Failure::NotFound(host) => seen(Row::HostNotFound, host),
            Failure::NoReply(who) => seen(Row::NoTimeReply, who),
            Failure::Refused(code) => seen(Row::TimeRefused, code),
            Failure::Unsynchronized => Row::TimeUnsynchronized.into(),
            Failure::Failed(fault) => fault.clone(),
        }
    }

    /// The log line that names it.
    pub fn note(&self) -> Note {
        Note::clock_check_failed(self.fault())
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Failure {
        Failure::Failed(Fault::of_io(&error))
    }
}

/// The check's failure for a lookup's.
fn unresolved(failure: dns::Failure, host: &str) -> Failure {
    match failure {
        dns::Failure::NoServer => Failure::NoDnsServer,
        dns::Failure::NotFound => Failure::NotFound(host.into()),
        other => Failure::Failed(other.fault()),
    }
}

/// One request to `server`; none when it stays silent.
fn ask(line: &mut Datagrams, server: SocketAddrV4, until: Deadline) -> Result<Option<Sample>, Failure> {
    let mut nonce = [0u8; 8];
    line.system.random(&mut nonce);
    let sent = ntp::Stamp(u64::from_be_bytes(nonce));
    line.socket.send_to(&ntp::request(sent), server)?;
    let asked = Instant::now();
    while let Some(Datagram { size, from }) = line.next(until)? {
        let at = Instant::now();
        if from != SocketAddr::V4(server) {
            continue;
        }
        let round_trip = at.duration_since(asked).as_millis() as i64;
        match ntp::read(&line.buffer[..size], sent, round_trip) {
            Ok(utc) => return Ok(Some(Sample { utc, at, server: *server.ip() })),
            Err(ntp::Refusal::Kiss(code)) => return Err(Failure::Refused(code)),
            Err(ntp::Refusal::Unsynchronized) => return Err(Failure::Unsynchronized),
            Err(ntp::Refusal::Short(_) | ntp::Refusal::Unrelated) => {}
        }
    }
    Ok(None)
}

/// Looks the host up, then asks its servers in turn.
pub fn check(system: &dyn Wire, target: &Target) -> Result<Sample, Failure> {
    let watch = Watch::new(&never, CLOCK_CHECK_TIMEOUT);
    let mut line = Datagrams::open(system, &watch)?;
    let found = dns::lookup(&mut line, target.dns, target.host, Deadline::after(CLOCK_LOOKUP_TIMEOUT));
    let servers = found.map_err(|failure| unresolved(failure, target.host))?;
    let mut refused = None;
    for server in servers {
        if watch.check() != Waited::Ready {
            break;
        }
        match ask(&mut line, SocketAddrV4::new(server, target.ntp_port), Deadline::after(CLOCK_SERVER_TIMEOUT)) {
            Ok(Some(sample)) => return Ok(sample),
            Ok(None) => {}
            Err(failure @ (Failure::Refused(_) | Failure::Unsynchronized)) => refused = Some(failure),
            Err(failure) => return Err(failure),
        }
    }
    Err(refused.unwrap_or_else(|| Failure::NoReply(target.host.into())))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::clock::ntp::tests::{NOON, reply};
    use crate::host::HostSystem;
    use crate::message::Message;
    use crate::net::dns::tests::answer;
    use crate::net::udp::tests::stand_in;

    const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

    /// DNS that names the local machine, or answers NXDOMAIN.
    fn dns(found: bool) -> SocketAddrV4 {
        stand_in(move |question| Some(if found { answer(question, 0, &[LOCAL]) } else { answer(question, 3, &[]) }))
    }

    fn check_with(dns: &[SocketAddrV4], ntp_port: u16) -> Result<Sample, Failure> {
        check(&HostSystem::default(), &Target { dns, host: HOST, ntp_port })
    }

    #[test]
    fn a_check_finds_network_time() {
        let ntp = stand_in(|request| Some(reply(request, NOON, NOON)));
        let silent = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), dns::PORT);
        let sample = check_with(&[silent, dns(true)], ntp.port()).unwrap();
        assert!((NOON..NOON + 200).contains(&sample.utc), "{}", sample.utc);
        assert!(sample.at.elapsed() < CLOCK_CHECK_TIMEOUT);
        assert_eq!(sample.server, LOCAL);
    }

    #[test]
    fn a_check_names_why_it_failed() {
        assert_eq!(check_with(&[], 1).unwrap_err(), Failure::NoDnsServer);
        assert_eq!(check_with(&[dns(false)], 1).unwrap_err(), Failure::NotFound(HOST.into()));
        let kiss = stand_in(|request| {
            let mut packet = reply(request, NOON, NOON);
            packet[1] = 0;
            packet[12..16].copy_from_slice(b"DENY");
            Some(packet)
        });
        assert_eq!(check_with(&[dns(true)], kiss.port()).unwrap_err(), Failure::Refused("DENY".into()));
    }

    #[test]
    fn failures_log_their_row_and_what_was_seen() {
        let line = |failure: Failure| {
            let note = failure.note();
            assert_eq!(note.message, Message::ClockCheckFailed);
            note.text(lang::Language::DEFAULT.locale())
        };
        assert_eq!(line(Failure::NoDnsServer), "CHECK network time: no DNS server");
        assert_eq!(line(Failure::NotFound(HOST.into())), "CHECK network time: host not found (pool.ntp.org)");
        let silent = line(Failure::NoReply(HOST.into()));
        assert_eq!(silent, "CHECK network time: no reply from the time server (pool.ntp.org)");
        assert_eq!(line(Failure::Refused("RATE".into())), "CHECK network time: time server refused (RATE)");
        assert_eq!(line(Failure::Unsynchronized), "CHECK network time: time server not synchronized");
        let down = Fault::of_io(&io::Error::from(io::ErrorKind::ConnectionReset));
        assert_eq!(Failure::Failed(down.clone()).fault(), down);
        let silent_dns = unresolved(dns::Failure::NoReply, HOST).fault();
        assert_eq!(silent_dns.failure, Row::NoDnsReply);
    }

    #[test]
    fn a_silent_server_ends_the_check_in_time() {
        let started = Instant::now();
        let silent = stand_in(|_| None);
        assert_eq!(check_with(&[dns(true)], silent.port()).unwrap_err(), Failure::NoReply(HOST.into()));
        assert!(started.elapsed() < CLOCK_CHECK_TIMEOUT + Duration::from_secs(1));
    }
}
