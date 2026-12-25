//! Network time over UDP, waiting in the poller.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::{Duration, Instant};

use super::{SECOND_MS, ntp, unix_seconds};
use crate::failure::{Failure as Row, Fault};
use crate::net::anchors::floor;
use crate::net::dns;
use crate::net::udp::{Datagram, Datagrams};
use crate::net::waits::{
    CLOCK_CHECK_TIMEOUT, CLOCK_LOOKUP_TIMEOUT, CLOCK_SERVER_TIMEOUT, Deadline, Waited, Watch, never,
};
use crate::platform::Wire;
use crate::state::Note;
use crate::time::{DAY_SECONDS, DateFormat, Y2K_UNIX_SECONDS, format_date};

/// The NTP pool that is asked.
pub const HOST: &str = "pool.ntp.org";

/// A day in milliseconds.
const DAY_MS: i64 = DAY_SECONDS as i64 * SECOND_MS;
/// Days from 2000 through 2099, all the hardware clock counts.
const CLOCK_DAYS: i64 = 36_525;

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
    /// Its day, before this app or past the clock.
    WrongDate(String),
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
            Failure::WrongDate(day) => seen(Row::TimeWrong, day),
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

/// The start of the day this app was built.
fn built_day() -> i64 {
    (floor::built() / DAY_SECONDS) as i64 * DAY_MS - Y2K_UNIX_SECONDS as i64 * SECOND_MS
}

/// Refuses a time before `earliest` or past the hardware clock.
fn believed(utc: i64, earliest: i64) -> Result<i64, Failure> {
    // Its last day is left to zones ahead of UTC.
    if (earliest..(CLOCK_DAYS - 1) * DAY_MS).contains(&utc) {
        return Ok(utc);
    }
    let day = format_date(unix_seconds(utc), DateFormat::YearMonthDay, lang::Language::DEFAULT);
    Err(Failure::WrongDate(day))
}

/// One request to `server`; none when it stays silent.
fn ask(line: &mut Datagrams, server: SocketAddrV4, until: Deadline, earliest: i64) -> Result<Option<Sample>, Failure> {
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
            Ok(utc) => return Ok(Some(Sample { utc: believed(utc, earliest)?, at, server: *server.ip() })),
            Err(ntp::Refusal::Kiss(code)) => return Err(Failure::Refused(code)),
            Err(ntp::Refusal::Unsynchronized) => return Err(Failure::Unsynchronized),
            Err(ntp::Refusal::Short(_) | ntp::Refusal::Unrelated) => {}
        }
    }
    Ok(None)
}

/// How long a check, its lookup and one server take.
struct Limits {
    whole: Duration,
    lookup: Duration,
    server: Duration,
}

const LIMITS: Limits =
    Limits { whole: CLOCK_CHECK_TIMEOUT, lookup: CLOCK_LOOKUP_TIMEOUT, server: CLOCK_SERVER_TIMEOUT };

/// Looks the host up, then asks its servers in turn.
pub fn check(system: &dyn Wire, target: &Target) -> Result<Sample, Failure> {
    check_since(system, target, built_day(), &LIMITS)
}

/// As `check`, with no time before `earliest` believed.
fn check_since(system: &dyn Wire, target: &Target, earliest: i64, limits: &Limits) -> Result<Sample, Failure> {
    let watch = Watch::new(&never, limits.whole);
    let mut line = Datagrams::open(system, &watch)?;
    let found = dns::lookup(&mut line, target.dns, target.host, Deadline::after(limits.lookup));
    let servers = found.map_err(|failure| unresolved(failure, target.host))?;
    let mut refused = None;
    for server in servers {
        if watch.check() != Waited::Ready {
            break;
        }
        match ask(&mut line, SocketAddrV4::new(server, target.ntp_port), Deadline::after(limits.server), earliest) {
            Ok(Some(sample)) => return Ok(sample),
            Ok(None) => {}
            Err(failure @ (Failure::Refused(_) | Failure::Unsynchronized | Failure::WrongDate(_))) => {
                refused = Some(failure);
            }
            Err(failure) => return Err(failure),
        }
    }
    Err(refused.unwrap_or_else(|| Failure::NoReply(target.host.into())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ntp::tests::{NOON, reply};
    use crate::host::HostSystem;
    use crate::message::Message;
    use crate::net::dns::tests::answer;
    use crate::net::udp::tests::stand_in;
    use crate::tests::waiting::{LONG, at_once};

    const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

    /// DNS that names the local machine, or answers NXDOMAIN.
    fn dns(found: bool) -> SocketAddrV4 {
        stand_in(move |question| Some(if found { answer(question, 0, &[LOCAL]) } else { answer(question, 3, &[]) }))
    }

    fn check_with(dns: &[SocketAddrV4], ntp_port: u16) -> Result<Sample, Failure> {
        check_within(&Limits { whole: LONG, lookup: LONG, server: LONG }, dns, ntp_port)
    }

    fn check_within(limits: &Limits, dns: &[SocketAddrV4], ntp_port: u16) -> Result<Sample, Failure> {
        check_since(&HostSystem::default(), &Target { dns, host: HOST, ntp_port }, NOON - DAY_MS, limits)
    }

    /// Whether `sample` is `NOON` and its way back since `began`.
    fn is_noon(sample: &Sample, began: Instant) -> bool {
        let way_back = u64::try_from(sample.utc - NOON).map(Duration::from_millis);
        way_back.is_ok_and(|way_back| began.elapsed() >= way_back) && sample.at >= began
    }

    #[test]
    fn a_check_finds_network_time() {
        let ntp = stand_in(|request| Some(reply(request, NOON, NOON)));
        let silent = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), dns::PORT);
        let began = Instant::now();
        let sample = check_with(&[silent, dns(true)], ntp.port()).unwrap();
        assert!(is_noon(&sample, began), "{}", sample.utc);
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
    fn a_day_before_the_app_or_past_the_clock_is_refused() {
        let past = |day: &str| Err(Failure::WrongDate(day.into()));
        assert_eq!(believed(NOON, NOON), Ok(NOON));
        assert_eq!(believed(NOON - 1, NOON), past("2026-11-26"));
        let last = (CLOCK_DAYS - 1) * DAY_MS;
        assert_eq!((believed(last - 1, NOON), believed(last, NOON)), (Ok(last - 1), past("2099-12-31")));
        assert_eq!(believed(-DAY_MS, NOON), past("1999-12-31"));
        assert_eq!(believed(CLOCK_DAYS * DAY_MS, NOON), past("2100-01-01"));
        assert_eq!(built_day() % DAY_MS, 0);
        assert!(
            unix_seconds(built_day()) <= floor::built() && floor::built() < unix_seconds(built_day()) + DAY_SECONDS
        );
    }

    #[test]
    fn a_server_with_a_wrong_date_is_named_after_the_others_were_asked() {
        // 1999 and 2101, as a server may state them.
        for (stated, day) in [(-DAY_MS, "1999-12-31"), ((CLOCK_DAYS + 365) * DAY_MS, "2101-01-01")] {
            let wrong = stand_in(move |request| Some(reply(request, stated, stated)));
            assert_eq!(check_with(&[dns(true)], wrong.port()).unwrap_err(), Failure::WrongDate(day.into()));
        }
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let mending = stand_in(move |request| {
            let time = if asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 { -DAY_MS } else { NOON };
            Some(reply(request, time, time))
        });
        let twice = stand_in(|question| Some(answer(question, 0, &[LOCAL, LOCAL])));
        let began = Instant::now();
        let sample = check_with(&[twice], mending.port()).unwrap();
        assert!(is_noon(&sample, began), "the next server is asked");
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
        let wrong = line(Failure::WrongDate("2101-01-01".into()));
        assert_eq!(wrong, "CHECK network time: time server gave a wrong date (2101-01-01)");
        let down = Fault::of_io(&io::Error::from(io::ErrorKind::ConnectionReset));
        assert_eq!(Failure::Failed(down.clone()).fault(), down);
        let silent_dns = unresolved(dns::Failure::NoReply, HOST).fault();
        assert_eq!(silent_dns.failure, Row::NoDnsReply);
    }

    #[test]
    fn a_silent_server_ends_the_check_in_time() {
        let (silent, moment) = (stand_in(|_| None), Duration::from_millis(50));
        let names = stand_in(|question| Some(answer(question, 0, &[LOCAL, LOCAL])));
        let limits = Limits { whole: LONG, lookup: LONG, server: moment };
        let ended = at_once(|| check_within(&limits, &[names], silent.port()));
        assert_eq!(ended.unwrap_err(), Failure::NoReply(HOST.into()), "each server has its share");
        let limits = Limits { whole: moment, lookup: LONG, server: LONG };
        assert!(at_once(|| check_within(&limits, &[names], silent.port())).is_err(), "the whole has its own");
        let limits = Limits { whole: LONG, lookup: moment, server: LONG };
        let unnamed = at_once(|| check_within(&limits, &[silent], 1)).unwrap_err();
        assert!(matches!(unnamed, Failure::Failed(_)), "{unnamed:?}");
        assert!(LIMITS.lookup + 2 * LIMITS.server <= LIMITS.whole);
    }
}
