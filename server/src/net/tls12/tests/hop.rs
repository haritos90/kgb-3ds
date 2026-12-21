//! The fall-back: which refusals retry, where, and how often.

use std::io::{self, Read, Write};
use std::net::Ipv4Addr;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::super::hop::{Dial, Duplex, Modern, Refusal, Talk, hop};
use super::super::keys::Suite;
use super::super::record::Kind;
use super::Wire;
use super::server::{Counted, HOST, PATIENCE, REQUEST, Script, plain_record, serve};
use crate::failure::{Failure, Fault};
use crate::homebrew::fetch::FetchError;
use crate::net::waits::Watch;

/// Where the TLS 1.3 try reached the site.
const FIRST: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);
/// How long a watched read waits before it looks again.
const SLICE: Duration = Duration::from_millis(20);
const REPLY: &[u8] = b"ok";
const TLS13_REPLY: &[u8] = b"over TLS 1.3";

/// What the site does with each try.
#[derive(Clone)]
enum Modern13 {
    /// Speaks TLS 1.3 and answers.
    Answers,
    /// Refuses the TLS 1.3 handshake so.
    Refuses(Refusal),
    /// Fails before any answer, as a stream does.
    Fails(FetchError),
}

/// What the TLS 1.2 try meets.
#[derive(Clone)]
enum Older {
    Serves(Script),
    /// Holds the connection open and says nothing.
    Stalls,
}

/// A site across a socket pair, noting each dial.
struct Site<'w> {
    modern: Modern13,
    older: Older,
    /// How long the TLS 1.3 try takes.
    first_try: Duration,
    /// Whether the TLS 1.3 try ends with a cancel pressed.
    cancels: Option<&'w AtomicBool>,
    watch: &'w Watch<'w>,
    dials: Vec<Ipv4Addr>,
    agreed: Vec<Suite>,
    random: Counted,
    servers: Vec<thread::JoinHandle<()>>,
}

/// A socket-pair end that waits in slices, heeding the watch.
struct Watched<'w> {
    stream: UnixStream,
    watch: &'w Watch<'w>,
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Some(ended) = FetchError::gave_up(self.watch.check()) {
                return Err(io::Error::other(ended));
            }
            match self.stream.read(buffer) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                read => return read,
            }
        }
    }
}

impl Write for Watched<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'w> Dial for Site<'w> {
    type Socket = Watched<'w>;
    type Random = Counted;

    fn modern<T>(&mut self, talk: &mut Talk<'_, T>) -> Modern<T> {
        self.dials.push(FIRST);
        thread::sleep(self.first_try);
        if let Some(cancel) = self.cancels {
            cancel.store(true, Ordering::Relaxed);
        }
        match self.modern.clone() {
            Modern13::Answers => Modern::Ended(talk(&mut Wire::new(TLS13_REPLY))),
            Modern13::Refuses(refusal) => Modern::Refused { refusal, peer: FIRST },
            Modern13::Fails(error) => Modern::Ended(Err(error)),
        }
    }

    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn redial(&mut self, peer: Ipv4Addr) -> Result<Watched<'w>, FetchError> {
        self.dials.push(peer);
        let (client, server) = UnixStream::pair().map_err(|error| FetchError::Lost(Fault::of_io(&error)))?;
        client.set_read_timeout(Some(SLICE)).unwrap();
        server.set_read_timeout(Some(PATIENCE)).unwrap();
        let older = self.older.clone();
        self.servers.push(thread::spawn(move || match older {
            Older::Serves(script) => drop(serve(&script, server)),
            // Reads until the client leaves.
            Older::Stalls => drop(io::copy(&mut &server, &mut io::sink())),
        }));
        Ok(Watched { stream: client, watch: self.watch })
    }

    fn random(&mut self) -> &mut Counted {
        &mut self.random
    }

    fn agreed(&mut self, suite: Suite) {
        self.agreed.push(suite);
    }
}

impl<'w> Site<'w> {
    fn new(modern: Modern13, older: Older, watch: &'w Watch<'w>) -> Site<'w> {
        let (first_try, cancels, dials, agreed) = (Duration::ZERO, None, Vec::new(), Vec::new());
        Site { modern, older, first_try, cancels, watch, dials, agreed, random: Counted(3), servers: Vec::new() }
    }

    /// One hop's body or failure, once the site's threads end.
    fn fetch(mut self) -> (Result<Vec<u8>, FetchError>, Vec<Ipv4Addr>, Vec<Suite>) {
        let watch = self.watch;
        let mut talk = |stream: &mut dyn Duplex| {
            stream.write_all(REQUEST).map_err(|error| FetchError::of_io(&error))?;
            let mut body = Vec::new();
            stream.read_to_end(&mut body).map_err(|error| FetchError::of_io(&error))?;
            Ok(body)
        };
        let fetched = hop(&mut self, watch, HOST, &mut talk);
        self.servers.drain(..).for_each(|server| drop(server.join()));
        (fetched, self.dials, self.agreed)
    }
}

fn never() -> bool {
    false
}

fn older_only() -> Older {
    Older::Serves(Script { reply: REPLY.to_vec(), ..Script::new(Suite::RsaAes128) })
}

const PROTOCOL_VERSION: Refusal = Refusal::Alert { is_fatal: true, description: 70 };
const HANDSHAKE_FAILURE: Refusal = Refusal::Alert { is_fatal: true, description: 40 };

#[test]
fn a_tls13_site_is_dialled_once() {
    let watch = Watch::new(&never, PATIENCE);
    let (fetched, dials, agreed) = Site::new(Modern13::Answers, older_only(), &watch).fetch();
    assert_eq!(fetched.unwrap(), TLS13_REPLY);
    assert_eq!((dials, agreed), (vec![FIRST], vec![]));
}

#[test]
fn a_tls12_site_is_dialled_once_more_at_the_same_address_and_answers() {
    for refusal in [PROTOCOL_VERSION, HANDSHAKE_FAILURE, Refusal::Suite] {
        let watch = Watch::new(&never, PATIENCE);
        let (fetched, dials, agreed) = Site::new(Modern13::Refuses(refusal), older_only(), &watch).fetch();
        assert_eq!(fetched.unwrap(), REPLY, "{refusal:?}");
        assert_eq!((dials, agreed), (vec![FIRST, FIRST], vec![Suite::RsaAes128]), "{refusal:?}");
    }
}

#[test]
fn a_site_speaking_neither_fails_after_two_dials_naming_the_step() {
    let mut refuses = Script::new(Suite::RsaAes128);
    refuses.before = vec![plain_record(Kind::Alert, &[2, 40])];
    let watch = Watch::new(&never, PATIENCE);
    let (fetched, dials, _) = Site::new(Modern13::Refuses(PROTOCOL_VERSION), Older::Serves(refuses), &watch).fetch();
    let error = fetched.unwrap_err();
    assert_eq!(error, FetchError::Tls("TLS 1.2 ServerHello: alert 40".into()));
    assert_eq!(error.fault().failure, Failure::SecureFailed);
    assert_eq!(dials, [FIRST, FIRST]);
}

#[test]
fn other_refusals_and_failures_never_dial_again() {
    let warned = Refusal::Alert { is_fatal: false, description: 70 };
    let internal = Refusal::Alert { is_fatal: true, description: 80 };
    let refusals = [Refusal::Other, warned, internal].map(|refusal| (Modern13::Refuses(refusal), FetchError::Refused));
    let lost = FetchError::Lost(Failure::ConnectionClosed.into());
    let cancelled = FetchError::Lost(Fault::cancelled());
    let failures = [FetchError::TimedOut, lost, cancelled].map(|error| (Modern13::Fails(error.clone()), error));
    for (modern, wanted) in refusals.into_iter().chain(failures) {
        let watch = Watch::new(&never, PATIENCE);
        let (fetched, dials, _) = Site::new(modern, older_only(), &watch).fetch();
        assert_eq!((fetched.unwrap_err(), dials), (wanted, vec![FIRST]));
    }
}

#[test]
fn a_cancel_between_the_tries_stops_before_the_second() {
    let cancel = AtomicBool::new(false);
    let stop = || cancel.load(Ordering::Relaxed);
    let watch = Watch::new(&stop, PATIENCE);
    let mut site = Site::new(Modern13::Refuses(PROTOCOL_VERSION), older_only(), &watch);
    site.cancels = Some(&cancel);
    let (fetched, dials, _) = site.fetch();
    assert_eq!((fetched.unwrap_err(), dials), (FetchError::Lost(Fault::cancelled()), vec![FIRST]));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_cancel_during_the_second_handshake_is_heard_at_once() {
    let cancel = AtomicBool::new(false);
    let stop = || cancel.load(Ordering::Relaxed);
    let watch = Watch::new(&stop, PATIENCE);
    let site = Site::new(Modern13::Refuses(PROTOCOL_VERSION), Older::Stalls, &watch);
    let started = Instant::now();
    let fetched = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(200));
            cancel.store(true, Ordering::Relaxed);
        });
        site.fetch()
    });
    assert_eq!((fetched.0.unwrap_err(), fetched.1), (FetchError::Lost(Fault::cancelled()), vec![FIRST, FIRST]));
    // Unheard, the stalled site would hold it for `PATIENCE`.
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
}

#[test]
fn one_head_deadline_spans_both_tries() {
    let limit = Duration::from_millis(1000);
    let started = Instant::now();
    let watch = Watch::new(&never, limit);
    let mut site = Site::new(Modern13::Refuses(PROTOCOL_VERSION), Older::Stalls, &watch);
    site.first_try = Duration::from_millis(800);
    let (fetched, dials, _) = site.fetch();
    let elapsed = started.elapsed();
    assert_eq!((fetched.unwrap_err(), dials), (FetchError::TimedOut, vec![FIRST, FIRST]));
    // A deadline per try would end past `first_try` plus `limit`.
    assert!(elapsed >= limit && elapsed < limit + Duration::from_millis(500), "{elapsed:?}");
}
