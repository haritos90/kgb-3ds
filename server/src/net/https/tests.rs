//! GETs through redirects, each hop checked as its trust asks.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::net::tls12::tests::server::Counted;
use crate::net::tls13::tests::checks::Made;
use crate::net::tls13::tests::server::{OK_REPLY, Script, Step, Wire};
use crate::x509::tests::CAPTURED;
use crate::x509::tests::build::{Spec, TestKey};
use crate::x509::{Refusal, Root, Untrusted};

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

/// Servers by host; every connection is new and counted.
struct Sites<'m> {
    roots: Vec<Root<'m>>,
    serve: Box<dyn Fn(&str) -> Script + 'm>,
    connected: Vec<String>,
    /// The name each hello asked for.
    names: Rc<RefCell<Vec<String>>>,
    notes: Vec<Note>,
}

impl<'m> Sites<'m> {
    fn new(made: &'m Made, serve: impl Fn(&str) -> Script + 'm) -> Sites<'m> {
        let (connected, names, notes) = (Vec::new(), Rc::default(), Vec::new());
        Sites { roots: made.anchors(), serve: Box::new(serve), connected, names, notes }
    }

    fn get(&mut self, url: &str, trust: Trust) -> Result<String, FetchError> {
        get(self, url, trust, |body| {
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
    type Socket = Wire;
    type Random = Counted;

    fn random(&mut self) -> Result<Counted, FetchError> {
        Ok(Counted(self.connected.len() as u64))
    }

    fn connect(&mut self, target: &Target) -> Result<Wire, FetchError> {
        self.connected.push(target.host.clone());
        Ok(Wire::noting((self.serve)(&target.host), self.names.clone()))
    }

    fn anchors(&self) -> Anchors<'_> {
        Anchors { roots: &self.roots, limited: &[], floor: CAPTURED }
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
    let made = Made::new();
    for trust in ALL {
        let mut sites = Sites::new(&made, |_| made.script(FIRST));
        assert!(shake(&mut sites, URL, trust).is_ok(), "{trust:?}");
        assert_eq!(sites.connected, [FIRST]);
    }
    let mut sites = Sites::new(&made, |_| orphan());
    let unknown = Refusal::UnknownAuthority(Untrusted::NoRoot);
    assert_eq!(shake(&mut sites, URL, Trust::Public), Err(FetchError::Certificate(unknown)));
    let mut sites = Sites::new(&made, |_| orphan());
    assert!(shake(&mut sites, URL, Trust::Proven).is_ok());
    assert_eq!(sites.verdicts(), [refused(unknown)]);
}

#[test]
fn a_checked_link_talks_once_and_only_to_a_proven_host() {
    let made = Made::new();
    let ask = |sites: &mut Sites<'_>| {
        let connect = |sites: &mut Sites<'_>| sites.connect(&Target::parse(URL).unwrap());
        checked(sites, FIRST, Trust::Public, connect, |mut stream| {
            stream.write_all(b"GET /file HTTP/1.1\r\n\r\n").map_err(|error| FetchError::of_io(&error))?;
            Response::read(stream).map(|response| response.status).map_err(|error| FetchError::of_io(&error))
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
