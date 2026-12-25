//! GETs through redirects, each hop checked as its trust asks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;
use crate::net::tls12::tests::server::Counted;
use crate::net::tls13::tests::checks::Made;
use crate::net::tls13::tests::server::{APPLICATION_DATA, OK_REPLY, Script, Step, Wire};
use crate::net::waits::{Deadline, LINK_HEAD_TIMEOUT, Lost, never};
use crate::tests::waiting::linger;
use crate::x509::tests::CAPTURED;
use crate::x509::tests::build::{Spec, TestKey};
use crate::x509::{Refusal, Roots, Untrusted};

const FIRST: &str = "files.example.net";
const SECOND: &str = "mirror.example.org";
const URL: &str = "https://files.example.net/file";
const MOVED_ON: &[u8] =
    b"HTTP/1.1 302 Found\r\nLocation: https://mirror.example.org/file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const MOVED_TO_PLAIN: &[u8] =
    b"HTTP/1.1 302 Found\r\nLocation: http://mirror.example.org/file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
/// What a TLS 1.2 server answers a TLS 1.3 hello.
const PROTOCOL_VERSION: u8 = 70;
const ALL: [Trust; 3] = [Trust::Public, Trust::Proven, Trust::Unchecked];

impl Random for Counted {
    fn has_failed(&self) -> bool {
        false
    }
}

/// A site's socket that waits as the console's does.
struct Line<'w> {
    wire: Wire,
    watch: &'w Watch<'w>,
    /// What each read waits; none is ready at once.
    pause: Option<Duration>,
}

impl embedded_io::ErrorType for Line<'_> {
    type Error = Lost;
}

impl embedded_io::Read for Line<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Lost> {
        let (wire, pause, is_ready) = (&mut self.wire, self.pause, Cell::new(self.pause.is_none()));
        let call = || {
            if !is_ready.get() {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            embedded_io::Read::read(wire, buffer).map_err(|_| io::ErrorKind::Other.into())
        };
        self.watch.until_moved(call, |_| {
            if let Some(pause) = pause {
                linger(pause);
            }
            is_ready.set(true);
            Ok(true)
        })
    }
}

impl embedded_io::Write for Line<'_> {
    fn write(&mut self, buffer: &[u8]) -> Result<usize, Lost> {
        let wire = &mut self.wire;
        let call = || embedded_io::Write::write(wire, buffer).map_err(|_| io::ErrorKind::Other.into());
        self.watch.until_moved(call, |_| Ok(true))
    }

    fn flush(&mut self) -> Result<(), Lost> {
        Ok(())
    }
}

/// Servers by host; every connection is new and counted.
struct Sites<'m> {
    roots: Roots<'m>,
    serve: Box<dyn Fn(&str) -> Script + 'm>,
    connected: Vec<String>,
    /// The name each hello asked for.
    names: Rc<RefCell<Vec<String>>>,
    notes: Vec<Note>,
    /// When each connection's head was due.
    heads: Vec<Option<Deadline>>,
    pause: Option<Duration>,
}

impl<'m> Sites<'m> {
    fn new(made: &'m Made, serve: impl Fn(&str) -> Script + 'm) -> Sites<'m> {
        let (connected, names, notes) = (Vec::new(), Rc::default(), Vec::new());
        let (heads, pause) = (Vec::new(), None);
        Sites { roots: made.anchors(), serve: Box::new(serve), connected, names, notes, heads, pause }
    }

    fn get(&mut self, url: &str, trust: Trust) -> Result<String, FetchError> {
        self.get_watched(url, trust, &Watch::new(&never, LINK_HEAD_TIMEOUT))
    }

    fn get_watched(&mut self, url: &str, trust: Trust, watch: &Watch<'_>) -> Result<String, FetchError> {
        get(self, url, trust, watch, |body| {
            let mut text = String::new();
            body.read_to_string(&mut text).map(|_| text)
        })?
        .map_err(|error| FetchError::of_io(&error))
    }

    fn names(&self) -> Vec<String> {
        self.names.borrow().clone()
    }

    /// What the check said, in order.
    fn verdicts(&self) -> Vec<Note> {
        let is_verdict = |note: &&Note| note.message != Note::https_request("", "").message;
        self.notes.iter().filter(is_verdict).cloned().collect()
    }
}

impl Reach for Sites<'_> {
    type Socket<'w>
        = Line<'w>
    where
        Self: 'w;
    type Random = Counted;

    fn random(&mut self) -> Result<Counted, FetchError> {
        Ok(Counted(self.connected.len() as u64))
    }

    fn connect<'w>(&mut self, target: &Target, watch: &'w Watch<'w>) -> Result<Line<'w>, FetchError>
    where
        Self: 'w,
    {
        self.connected.push(target.host.clone());
        self.heads.push(watch.head());
        if let Some(ended) = FetchError::gave_up(watch.check()) {
            return Err(ended);
        }
        Ok(Line { wire: Wire::noting((self.serve)(&target.host), self.names.clone()), watch, pause: self.pause })
    }

    fn anchors(&self) -> Anchors<'_> {
        Anchors { roots: &self.roots, floor: CAPTURED }
    }

    fn note(&mut self, note: Note) {
        self.notes.push(note);
    }
}

/// The first host sends the fetch on to the second.
fn moving(made: &Made, host: &str) -> Script {
    match host {
        FIRST => made.script(FIRST).reply(MOVED_ON),
        _ => made.script(SECOND),
    }
}

/// A chain no carried root vouches for.
fn orphan() -> Script {
    let (issuer, key) = (TestKey::p256(5), TestKey::p256(3));
    Script::new(vec![Spec::leaf(FIRST, "Nobody Known", &key).signed_by(&issuer)], key)
}

fn refused(refusal: Refusal) -> Note {
    Note::certificate_refused(FIRST, certificate_fault(refusal))
}

#[test]
fn every_host_of_a_fetch_is_checked_by_its_own_name() {
    let made = Made::new();
    for trust in [Trust::Public, Trust::Proven] {
        let mut sites = Sites::new(&made, |host| moving(&made, host));
        assert_eq!(sites.get(URL, trust).as_deref(), Ok("hello"), "{trust:?}");
        assert_eq!(sites.connected, [FIRST, SECOND]);
        assert_eq!(sites.names(), [FIRST, SECOND], "each hello names its host");
        let checked = vec![Note::certificate_checked(FIRST), Note::certificate_checked(SECOND)];
        assert_eq!(sites.verdicts(), checked, "{trust:?}");
    }
    let mut sites = Sites::new(&made, |host| moving(&made, host));
    assert_eq!(sites.get(URL, Trust::Unchecked).as_deref(), Ok("hello"));
    assert!(sites.verdicts().is_empty(), "nothing checked, nothing said");
}

#[test]
fn a_check_is_logged_under_the_name_given() {
    let made = Made::new();
    let mut sites = Sites::new(&made, |host| moving(&made, host));
    let (target, watch) = (Target::parse(URL).unwrap(), Watch::new(&never, LINK_HEAD_TIMEOUT));
    checked(&mut sites, &target, "***", Trust::Public, &watch, |_| Ok(())).unwrap();
    assert_eq!((sites.names(), sites.verdicts()), (vec![FIRST.into()], vec![Note::certificate_checked("***")]));
}

#[test]
fn a_repeated_fetch_logs_its_request_and_no_second_check() {
    let made = Made::new();
    let request = |host: &str| Note::https_request(host, CLIENT);
    let first =
        vec![request(FIRST), Note::certificate_checked(FIRST), request(SECOND), Note::certificate_checked(SECOND)];
    for trust in [Trust::Public, Trust::Proven] {
        let mut sites = Sites::new(&made, |host| moving(&made, host));
        assert_eq!(sites.get(URL, trust).as_deref(), Ok("hello"));
        assert_eq!(std::mem::take(&mut sites.notes), first, "{trust:?}");
        assert_eq!(sites.get(URL, trust).as_deref(), Ok("hello"));
        assert_eq!(std::mem::take(&mut sites.notes), [request(FIRST), request(SECOND)], "{trust:?}: checked before");
        sites.serve = Box::new(|_| orphan());
        let unknown = Refusal::UnknownAuthority(Untrusted::NoRoot);
        let (got, said) = (sites.get(URL, trust), std::mem::take(&mut sites.notes));
        match trust {
            Trust::Public => assert_eq!((got, said), (Err(FetchError::Certificate(unknown)), vec![request(FIRST)])),
            _ => assert_eq!((got.as_deref(), said), (Ok("hello"), vec![request(FIRST), refused(unknown)])),
        }
        sites.serve = Box::new(|host| moving(&made, host));
        assert_eq!(sites.get(URL, trust).as_deref(), Ok("hello"));
        assert_eq!(sites.notes, [request(FIRST), request(SECOND)], "{trust:?}: the kept chains stay");
    }
}

#[test]
fn a_redirect_to_a_host_showing_the_first_hosts_certificate_is_refused() {
    let made = Made::new();
    let serve = |host: &str| match host {
        FIRST => made.script(FIRST).reply(MOVED_ON),
        _ => made.script(FIRST),
    };
    let mut sites = Sites::new(&made, serve);
    assert_eq!(sites.get(URL, Trust::Public), Err(FetchError::Certificate(Refusal::WrongName)));
    assert_eq!(sites.connected, [FIRST, SECOND]);
    let mut sites = Sites::new(&made, serve);
    assert_eq!(sites.get(URL, Trust::Proven).as_deref(), Ok("hello"));
    let wrong = Note::certificate_refused(SECOND, certificate_fault(Refusal::WrongName));
    assert_eq!(sites.verdicts(), [Note::certificate_checked(FIRST), wrong]);
}

#[test]
fn a_refused_certificate_ends_the_fetch_on_its_one_connection() {
    let made = Made::new();
    let unknown = Refusal::UnknownAuthority(Untrusted::NoRoot);
    let forged = || {
        let (chain, _) = made.chain(FIRST);
        Script::new(chain, TestKey::p256(8))
    };
    let cases: [(&dyn Fn() -> Script, Refusal); 4] = [
        (&orphan, unknown),
        (&|| made.script(SECOND), Refusal::WrongName),
        (&forged, Refusal::BadSignature),
        (&|| made.script(FIRST).steps(&[Step::Extensions, Step::Finished]), Refusal::NoCertificate),
    ];
    for (serve, refusal) in cases {
        let mut sites = Sites::new(&made, |_| serve());
        assert_eq!(sites.get(URL, Trust::Public), Err(FetchError::Certificate(refusal)));
        assert_eq!(sites.connected, [FIRST], "{refusal:?}: no second try");
        assert!(sites.verdicts().is_empty(), "the failure says it");
        let mut sites = Sites::new(&made, |_| serve());
        assert_eq!(sites.get(URL, Trust::Proven).as_deref(), Ok("hello"), "{refusal:?}");
        assert_eq!((sites.connected.len(), sites.verdicts()), (1, vec![refused(refusal)]));
    }
}

#[test]
fn a_site_without_tls_1_3_is_old_security_when_public() {
    let made = Made::new();
    let serve = |_: &str| Script { refuses: Some(PROTOCOL_VERSION), ..made.script(FIRST) };
    let ends = [
        (Trust::Public, FetchError::Certificate(Refusal::OldSecurity)),
        (Trust::Proven, FetchError::Refused),
        (Trust::Unchecked, FetchError::Refused),
    ];
    for (trust, ended) in ends {
        let mut sites = Sites::new(&made, serve);
        assert_eq!(sites.get(URL, trust), Err(ended));
        assert_eq!(sites.connected, [FIRST], "{trust:?}: no older try");
    }
}

#[test]
fn plain_addresses_are_never_fetched() {
    let made = Made::new();
    let plain = "http://files.example.net/file";
    let ends = [
        (Trust::Public, FetchError::Certificate(Refusal::NotEncrypted)),
        (Trust::Proven, FetchError::Insecure(plain.into())),
        (Trust::Unchecked, FetchError::Insecure(plain.into())),
    ];
    for (trust, ended) in ends {
        let mut sites = Sites::new(&made, |host| moving(&made, host));
        assert_eq!(sites.get(plain, trust), Err(ended));
        assert!(sites.connected.is_empty());
    }
    for trust in ALL {
        let mut sites = Sites::new(&made, |_| made.script(FIRST).reply(MOVED_TO_PLAIN));
        let left = FetchError::Insecure("http://mirror.example.org/file".into());
        assert_eq!(sites.get(URL, trust), Err(left), "{trust:?}");
        assert_eq!(sites.connected, [FIRST]);
    }
}

#[test]
fn a_handshake_is_timed_and_checked_as_asked() {
    let (made, watch) = (Made::new(), Watch::new(&never, LINK_HEAD_TIMEOUT));
    for trust in ALL {
        let mut sites = Sites::new(&made, |_| made.script(FIRST));
        assert!(shake(&mut sites, URL, trust, &watch).is_ok(), "{trust:?}");
        assert_eq!(sites.connected, [FIRST]);
        // A first check, a repeated one, then a first again.
        assert!(shake(&mut sites, URL, trust, &watch).is_ok(), "{trust:?}");
        let checks = usize::from(trust != Trust::Unchecked);
        assert_eq!(sites.verdicts(), vec![Note::certificate_checked(FIRST); checks], "{trust:?}");
        sites.roots.forget_all();
        assert!(shake(&mut sites, URL, trust, &watch).is_ok(), "{trust:?}");
        assert_eq!((sites.connected.len(), sites.verdicts().len()), (3, 2 * checks), "{trust:?}");
    }
    let mut sites = Sites::new(&made, |_| orphan());
    let unknown = Refusal::UnknownAuthority(Untrusted::NoRoot);
    assert_eq!(shake(&mut sites, URL, Trust::Public, &watch), Err(FetchError::Certificate(unknown)));
    let mut sites = Sites::new(&made, |_| orphan());
    assert!(shake(&mut sites, URL, Trust::Proven, &watch).is_ok());
    assert_eq!(sites.verdicts(), [refused(unknown)]);
}

#[test]
fn a_checked_link_talks_once_and_only_to_a_proven_host() {
    let made = Made::new();
    let ask = |sites: &mut Sites<'_>| {
        let (target, watch) = (Target::parse(URL).unwrap(), Watch::new(&never, LINK_HEAD_TIMEOUT));
        checked(sites, &target, &target.host, Trust::Public, &watch, |stream| {
            response::ask(stream, "GET /file HTTP/1.1\r\n\r\n", &watch).map(|response| response.status)
        })
    };
    let mut sites = Sites::new(&made, |_| made.script(FIRST));
    assert_eq!(ask(&mut sites), Ok(STATUS_OK));
    assert_eq!((sites.connected.len(), sites.verdicts()), (1, vec![Note::certificate_checked(FIRST)]));
    let old = || Script { refuses: Some(PROTOCOL_VERSION), ..made.script(FIRST) };
    let cases: [(&dyn Fn() -> Script, Refusal); 3] = [
        (&orphan, Refusal::UnknownAuthority(Untrusted::NoRoot)),
        (&|| made.script(SECOND), Refusal::WrongName),
        (&old, Refusal::OldSecurity),
    ];
    for (serve, refusal) in cases {
        let mut sites = Sites::new(&made, |_| serve());
        assert_eq!(ask(&mut sites), Err(FetchError::Certificate(refusal)));
        assert_eq!(sites.connected, [FIRST], "{refusal:?}: no second try");
    }
}

#[test]
fn a_body_without_length_is_whole_only_after_a_goodbye() {
    let made = Made::new();
    let fetch = |reply: &'static [u8], is_polite: bool, trust: Trust| {
        let mut sites = Sites::new(&made, |_| Script { is_polite, ..made.script(FIRST).reply(reply) });
        sites.get(URL, trust)
    };
    let open_ended: &[u8] = b"HTTP/1.1 200 OK\r\n\r\nhalf of it";
    let cut = || Err(FetchError::Lost(Failure::ConnectionClosed.into()));
    assert_eq!(fetch(open_ended, true, Trust::Public), Ok("half of it".into()));
    assert_eq!(fetch(open_ended, false, Trust::Public), cut());
    // A signature or nobody vouches for these: any end does.
    assert_eq!(fetch(open_ended, false, Trust::Proven), Ok("half of it".into()));
    assert_eq!(fetch(open_ended, false, Trust::Unchecked), Ok("half of it".into()));
    // A length and chunks tell their own end.
    assert_eq!(fetch(OK_REPLY, false, Trust::Public), Ok("hello".into()));
    let chunked: &[u8] = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n";
    assert_eq!(fetch(chunked, false, Trust::Public), Ok("hello".into()));
    let endless: &[u8] = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n";
    assert_eq!(fetch(endless, true, Trust::Public), cut());
}

#[test]
fn a_cancel_ends_a_fetch_at_any_moment() {
    let made = Made::new();
    let asked = Cell::new(0);
    let fetch = |calm: usize| {
        asked.set(0);
        let stop = || asked.replace(asked.get() + 1) >= calm;
        let mut sites = Sites::new(&made, |host| moving(&made, host));
        let got = sites.get_watched(URL, Trust::Public, &Watch::new(&stop, LINK_HEAD_TIMEOUT));
        (got, sites.connected.len())
    };
    assert_eq!(fetch(usize::MAX), (Ok("hello".into()), 2));
    let looks = asked.get();
    assert!(looks > 20, "each read and write looks: {looks}");
    let mut most = 0;
    for calm in 0..looks {
        let (got, connected) = fetch(calm);
        assert_eq!(got, Err(FetchError::Lost(Fault::cancelled())), "after {calm} looks");
        assert_eq!(asked.get(), calm + 1, "nothing goes on after a cancel");
        most = most.max(connected);
    }
    assert_eq!(most, 2, "the second hop as well");
}

#[test]
fn one_time_limit_spans_every_hop_up_to_the_body() {
    let made = Made::new();
    let mut sites = Sites::new(&made, |host| moving(&made, host));
    let watch = Watch::new(&never, LINK_HEAD_TIMEOUT);
    assert_eq!(sites.get_watched(URL, Trust::Public, &watch).as_deref(), Ok("hello"));
    let [Some(first), Some(second)] = sites.heads[..] else { panic!("{:?}", sites.heads) };
    assert_eq!((first, watch.head()), (second, None), "the body has none");
    for trust in ALL {
        let mut sites = Sites::new(&made, |_| made.script(FIRST));
        let late = Watch::new(&never, Duration::ZERO);
        assert_eq!(sites.get_watched(URL, trust, &late), Err(FetchError::TimedOut), "{trust:?}");
        assert_eq!(shake(&mut sites, URL, trust, &late), Err(FetchError::TimedOut), "{trust:?}");
    }
}

/// An answer with `empty` hollow records before its body.
fn hollow(made: &Made, empty: usize) -> Script {
    let mut script = made.script(FIRST).reply(b"hello");
    script.after.push([b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n", &[APPLICATION_DATA][..]].concat());
    script.after.extend(vec![vec![APPLICATION_DATA]; empty]);
    script
}

#[test]
fn records_that_carry_nothing_end_a_body() {
    let made = Made::new();
    let get = |empty: usize, pause: Option<Duration>, watch: &Watch<'_>| {
        let mut sites = Sites::new(&made, |_| hollow(&made, empty));
        sites.pause = pause;
        sites.get_watched(URL, Trust::Public, watch)
    };
    let watch = || Watch::new(&never, LINK_HEAD_TIMEOUT);
    assert_eq!(get(100, None, &watch()).as_deref(), Ok("hello"));
    assert_eq!(get(4000, None, &watch()), Err(FetchError::TimedOut), "sent without a pause");
    // One now and then: under the least allowed.
    let slow = watch().paced(Duration::from_millis(20), 6);
    assert_eq!(get(2000, Some(Duration::from_millis(1)), &slow), Err(FetchError::TimedOut));
}
