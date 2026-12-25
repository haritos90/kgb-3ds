//! The certificate check through whole handshakes with a scripted server.

use embedded_tls::blocking::{
    Aes256GcmSha384, CertificateEntryRef, CertificateRef, CertificateVerifyRef, CryptoProvider, TlsConnection,
    TlsVerifier,
};
use embedded_tls::{SignatureScheme, TlsError};
use sha2::{Digest, Sha256, Sha384};

use super::super::{Anchors, Checker, Checking, READ_RECORD_BYTES, Unopened, Verdict, WRITE_RECORD_BYTES, handshake};
use super::server::{ALERT, CERTIFICATE_REQUEST, FINISHED, KEY_UPDATE, Script, Step, Wire};
use crate::homebrew::fetch::Trust;
use crate::net::tls12::tests::server::{Counted, HOST};
use crate::x509::tests::build::{Spec, TestKey, extension};
use crate::x509::tests::{CAPTURED, HOSTS, certificates, content, not_after, roots};
use crate::x509::{Hash, Refusal, Root, Roots, Searched, Unsupported, Untrusted};

/// What the check refuses for messages out of their order.
const OUT_OF_ORDER: Refusal = Refusal::Unsupported(Unsupported::Malformed);
/// The alert a refusing client sends: fatal, bad_certificate.
const BAD_CERTIFICATE: [u8; 2] = [2, 42];
const ROOT: &str = "Example Test Root";
pub const MIDDLE: &str = "Example Test Issuer";
const OTHER_HOST: &str = "mirror.example.org";

/// A root, an issuer under it, and leaves for hosts.
pub struct Made {
    pub root: Vec<u8>,
    middle: Vec<u8>,
    middle_key: TestKey,
}

impl Made {
    pub fn new() -> Made {
        let (root_key, middle_key) = (TestKey::p256(1), TestKey::p256(2));
        let root = Spec::authority(ROOT, ROOT, &root_key).signed_by(&root_key);
        let middle = Spec::authority(MIDDLE, ROOT, &middle_key).signed_by(&root_key);
        Made { root, middle, middle_key }
    }

    /// The chain a server for `host` sends, and its key.
    pub fn chain(&self, host: &'static str) -> (Vec<Vec<u8>>, TestKey) {
        self.chain_of(&Spec::leaf(host, MIDDLE, &leaf_key()))
    }

    pub fn chain_of(&self, leaf: &Spec<'_>) -> (Vec<Vec<u8>>, TestKey) {
        (vec![leaf.signed_by(&self.middle_key), self.middle.clone()], leaf_key())
    }

    pub fn script(&self, host: &'static str) -> Script {
        let (chain, key) = self.chain(host);
        Script::new(chain, key)
    }

    pub fn anchors(&self) -> Roots<'_> {
        Roots::new(vec![Root::of(&self.root).unwrap()], Vec::new())
    }
}

pub fn leaf_key() -> TestKey {
    TestKey::p256(3)
}

/// The handshake's outcome, and what the client said.
pub struct Ran {
    pub opened: Result<Verdict, Unopened>,
    wire: Wire,
}

impl Ran {
    /// Whether the client sent its Finished: the handshake completed.
    pub fn has_finished(&self) -> bool {
        self.wire.client_records().iter().any(|(kind, said)| *kind == 0x16 && said.first() == Some(&FINISHED))
    }

    /// Whether the client told the server its certificate was bad.
    pub fn has_refused(&self) -> bool {
        self.wire.client_records().iter().any(|(kind, said)| [ALERT, 0x14].contains(kind) && said == &BAD_CERTIFICATE)
    }
}

pub fn run(script: Script, host: &str, trust: Trust, anchors: Anchors<'_>) -> Ran {
    let (mut read_records, mut write_records) = (vec![0; READ_RECORD_BYTES], vec![0; WRITE_RECORD_BYTES]);
    let mut connection = TlsConnection::new(Wire::new(script), &mut read_records, &mut write_records);
    let opened = handshake(&mut connection, host, trust, anchors, &mut Counted(7));
    let wire = connection.close().unwrap_or_else(|(wire, _)| wire);
    Ran { opened, wire }
}

/// Under Public `script` is refused; under Proven, passed but kept.
fn refused_and_kept(made: &Made, script: impl Fn() -> Script, host: &str, floor: u64, refusal: Refusal) {
    let roots = made.anchors();
    let anchors = Anchors { roots: &roots, floor };
    let public = run(script(), host, Trust::Public, anchors);
    assert!(matches!(public.opened, Err(Unopened::Certificate(found)) if found == refusal), "{:?}", public.opened);
    assert!(!public.has_finished() && public.has_refused(), "refused before the client's Finished");
    let proven = run(script(), host, Trust::Proven, anchors);
    assert!(matches!(proven.opened, Ok(Some(Err(found))) if found == refusal), "{:?}", proven.opened);
    assert!(proven.has_finished() && !proven.has_refused(), "a proven fetch goes on");
    let unchecked = run(script(), host, Trust::Unchecked, anchors);
    assert!(matches!(unchecked.opened, Ok(None)), "{:?}", unchecked.opened);
    assert!(unchecked.has_finished());
}

#[test]
fn a_whole_proof_passes_under_every_trust() {
    let made = Made::new();
    let roots = made.anchors();
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    for trust in [Trust::Public, Trust::Proven] {
        let ran = run(made.script(HOST), HOST, trust, anchors);
        assert!(matches!(ran.opened, Ok(Some(Ok(_)))), "{trust:?}: {:?}", ran.opened);
        assert!(ran.has_finished());
        assert_eq!(ran.wire.host(), Some(HOST));
    }
    let cut = [Step::Extensions, Step::Cut, Step::Certificate(&[]), Step::Cut, Step::Verify, Step::Cut, Step::Finished];
    let ran = run(made.script(HOST).steps(&cut), HOST, Trust::Public, anchors);
    assert!(matches!(ran.opened, Ok(Some(Ok(_)))), "one message a record: {:?}", ran.opened);
}

#[test]
fn a_chain_to_no_carried_root_is_refused() {
    let made = Made::new();
    let roots = Roots::default();
    let none = Anchors { roots: &roots, floor: CAPTURED };
    let refusal = Refusal::UnknownAuthority(Untrusted::NoRoot);
    let ran = run(made.script(HOST), HOST, Trust::Public, none);
    assert!(matches!(ran.opened, Err(Unopened::Certificate(found)) if found == refusal), "{:?}", ran.opened);
    assert!(ran.has_refused());
    let ran = run(made.script(HOST), HOST, Trust::Proven, none);
    assert!(matches!(ran.opened, Ok(Some(Err(found))) if found == refusal), "{:?}", ran.opened);
}

#[test]
fn each_failure_is_refused_when_public_and_kept_when_proven() {
    let made = Made::new();
    let refusal = Refusal::UnknownAuthority(Untrusted::NoRoot);
    let orphan = || {
        let key = TestKey::p256(5);
        Script::new(vec![Spec::leaf(HOST, "Nobody Known", &leaf_key()).signed_by(&key)], leaf_key())
    };
    refused_and_kept(&made, orphan, HOST, CAPTURED, refusal);
    refused_and_kept(&made, || made.script(OTHER_HOST), HOST, CAPTURED, Refusal::WrongName);
    let (chain, _) = made.chain(HOST);
    let ended = not_after(&chain[0]) + 1;
    refused_and_kept(&made, || made.script(HOST), HOST, ended, Refusal::Expired);
    let critical = || {
        let (chain, key) =
            made.chain_of(&Spec::leaf(HOST, MIDDLE, &leaf_key()).with(extension(&[0x2A, 0x03], true, &[])));
        Script::new(chain, key)
    };
    refused_and_kept(&made, critical, HOST, CAPTURED, Refusal::Unsupported(Unsupported::CriticalExtension));
    let forged = || {
        let (chain, _) = made.chain(HOST);
        Script::new(chain, TestKey::p256(8))
    };
    refused_and_kept(&made, forged, HOST, CAPTURED, Refusal::BadSignature);
}

#[test]
fn an_authority_whose_names_nss_limits_is_refused_when_public_and_kept_when_proven() {
    let made = Made::new();
    let limited = vec![Root::of(&made.middle).unwrap().subject];
    let roots = Roots::new(vec![Root::of(&made.root).unwrap()], limited);
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    let refusal = Refusal::Unsupported(Unsupported::NameConstraints);
    let public = run(made.script(HOST), HOST, Trust::Public, anchors);
    assert!(matches!(public.opened, Err(Unopened::Certificate(found)) if found == refusal), "{:?}", public.opened);
    assert!(!public.has_finished() && public.has_refused());
    let proven = run(made.script(HOST), HOST, Trust::Proven, anchors);
    assert!(matches!(proven.opened, Ok(Some(Err(found))) if found == refusal), "{:?}", proven.opened);
}

#[test]
fn a_server_that_sends_no_certificate_is_refused_before_the_client_finishes() {
    let made = Made::new();
    let bare = [Step::Extensions, Step::Finished];
    refused_and_kept(&made, || made.script(HOST).steps(&bare), HOST, CAPTURED, Refusal::NoCertificate);
    let unsigned = [Step::Extensions, Step::Certificate(&[]), Step::Finished];
    refused_and_kept(&made, || made.script(HOST).steps(&unsigned), HOST, CAPTURED, Refusal::NoCertificate);
}

#[test]
fn a_proof_after_finished_in_the_same_record_comes_too_late() {
    let made = Made::new();
    let late = [Step::Extensions, Step::Finished, Step::Certificate(&[]), Step::Verify];
    refused_and_kept(&made, || made.script(HOST).steps(&late), HOST, CAPTURED, Refusal::NoCertificate);
}

#[test]
fn messages_out_of_order_are_refused() {
    let made = Made::new();
    let cases: [&[Step]; 4] = [
        &[Step::Extensions, Step::Certificate(&[]), Step::Certificate(&[]), Step::Verify, Step::Finished],
        &[Step::Extensions, Step::Verify, Step::Certificate(&[]), Step::Verify, Step::Finished],
        &[Step::Extensions, Step::Certificate(&[]), Step::Verify, Step::Verify, Step::Finished],
        &[Step::Extensions, Step::Certificate(&[7]), Step::Verify, Step::Finished],
    ];
    for steps in cases {
        refused_and_kept(&made, || made.script(HOST).steps(steps), HOST, CAPTURED, OUT_OF_ORDER);
    }
}

#[test]
fn certificate_verify_signs_the_transcript_up_to_certificate() {
    let made = Made::new();
    let stale = [Step::Extensions, Step::Certificate(&[]), Step::VerifyStale, Step::Finished];
    refused_and_kept(&made, || made.script(HOST).steps(&stale), HOST, CAPTURED, Refusal::BadSignature);
}

#[test]
fn the_transcript_is_as_long_as_the_suite_hash() {
    let made = Made::new();
    let roots = made.anchors();
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    let (chain, key) = made.chain(HOST);
    let mut certificate = CertificateRef::with_context(&[]);
    chain.iter().for_each(|bytes| certificate.add(CertificateEntryRef::X509(bytes)).unwrap());
    let mut transcript = Sha384::new();
    transcript.update(b"the handshake so far");
    let signature = key.sign(&content(&transcript.clone().finalize()), Hash::Sha256);
    let mut checker = Checker::new(HOST, anchors, true);
    TlsVerifier::<Aes256GcmSha384>::verify_certificate(&mut checker, &transcript, certificate).unwrap();
    let verify =
        CertificateVerifyRef { signature_scheme: SignatureScheme::EcdsaSecp256r1Sha256, signature: &signature };
    TlsVerifier::<Aes256GcmSha384>::verify_signature(&mut checker, verify).unwrap();
    TlsVerifier::<Aes256GcmSha384>::verify_finished(&mut checker).unwrap();
    assert_eq!(checker.verdict(), Ok(Searched::Now));
    let shorter = key.sign(&content(&Sha256::digest(b"the handshake so far")), Hash::Sha256);
    let mut certificate = CertificateRef::with_context(&[]);
    chain.iter().for_each(|bytes| certificate.add(CertificateEntryRef::X509(bytes)).unwrap());
    let mut checker = Checker::new(HOST, anchors, false);
    TlsVerifier::<Aes256GcmSha384>::verify_certificate(&mut checker, &transcript, certificate).unwrap();
    let verify = CertificateVerifyRef { signature_scheme: SignatureScheme::EcdsaSecp256r1Sha256, signature: &shorter };
    TlsVerifier::<Aes256GcmSha384>::verify_signature(&mut checker, verify).unwrap();
    assert_eq!(checker.verdict(), Err(Refusal::BadSignature));
}

#[test]
fn the_verifier_is_always_there() {
    let roots = Roots::default();
    let none = Anchors { roots: &roots, floor: 0 };
    for is_required in [true, false] {
        let mut checking = Checking::new(Counted(1), Checker::new(HOST, none, is_required));
        assert!(CryptoProvider::verifier(&mut checking).is_ok());
    }
    let checker = Checker::new(HOST, none, true);
    assert_eq!(checker.verdict(), Err(Refusal::NoCertificate), "nothing heard proves nothing");
}

#[test]
fn a_second_connection_proves_itself_again() {
    let made = Made::new();
    let roots = made.anchors();
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    let first = run(made.script(HOST), HOST, Trust::Public, anchors);
    assert!(matches!(first.opened, Ok(Some(Ok(_)))), "{:?}", first.opened);
    let unproven = [Step::Extensions, Step::Verify, Step::Finished];
    let second = run(made.script(HOST).steps(&unproven), HOST, Trust::Public, anchors);
    assert!(matches!(second.opened, Err(Unopened::Certificate(OUT_OF_ORDER))), "{:?}", second.opened);
}

#[test]
fn every_captured_chain_reaches_certificate_verify() {
    let roots = Roots::new(roots(), Vec::new());
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    for (host, chain, _) in HOSTS {
        let chain: Vec<Vec<u8>> = certificates(chain).into_iter().map(<[u8]>::to_vec).collect();
        let script = || Script::new(chain.clone(), TestKey::p256(3));
        let ran = run(script(), host, Trust::Proven, anchors);
        assert!(matches!(ran.opened, Ok(Some(Err(Refusal::BadSignature)))), "{host}: {:?}", ran.opened);
        let ran = run(script(), host, Trust::Public, anchors);
        assert!(matches!(ran.opened, Err(Unopened::Certificate(Refusal::BadSignature))), "{host}: {:?}", ran.opened);
        let ran = run(script(), host, Trust::Unchecked, anchors);
        assert!(matches!(ran.opened, Ok(None)), "{host}: {:?}", ran.opened);
    }
}

#[test]
fn a_handshake_message_after_the_handshake_ends_the_read_under_every_trust() {
    let made = Made::new();
    let roots = made.anchors();
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    // A KeyUpdate; a CertificateRequest without context or extensions.
    for (kind, body) in [(KEY_UPDATE, &[0][..]), (CERTIFICATE_REQUEST, &[0, 0, 0])] {
        for trust in [Trust::Unchecked, Trust::Proven, Trust::Public] {
            let read = first_read(made.script(HOST).after(kind, body), trust, anchors);
            assert!(read.is_err(), "{kind} {trust:?}: {read:?}");
        }
    }
}

/// What the first read after a whole handshake gives.
fn first_read(script: Script, trust: Trust, anchors: Anchors<'_>) -> Result<usize, TlsError> {
    let (mut read_records, mut write_records) = (vec![0; READ_RECORD_BYTES], vec![0; WRITE_RECORD_BYTES]);
    let mut connection = TlsConnection::new(Wire::new(script), &mut read_records, &mut write_records);
    let opened = handshake(&mut connection, HOST, trust, anchors, &mut Counted(7));
    assert!(opened.is_ok(), "{trust:?}: {opened:?}");
    connection.read(&mut [0; 64])
}

#[test]
fn a_record_that_opens_to_nothing_is_refused_in_and_after_the_handshake() {
    let made = Made::new();
    let roots = made.anchors();
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    for trust in [Trust::Unchecked, Trust::Proven, Trust::Public] {
        let ran = run(made.script(HOST).steps(&[Step::Empty]), HOST, trust, anchors);
        assert!(matches!(ran.opened, Err(Unopened::Failed(TlsError::InvalidRecord))), "{trust:?}: {:?}", ran.opened);
        let read = first_read(made.script(HOST).empty_after(), trust, anchors);
        assert!(matches!(read, Err(TlsError::InvalidRecord)), "{trust:?}: {read:?}");
    }
}

#[test]
fn sni_is_sent_for_host_names_and_omitted_for_ip_addresses() {
    let made = Made::new();
    let roots = made.anchors();
    let anchors = Anchors { roots: &roots, floor: CAPTURED };
    for host in [HOST, "files.example.net."] {
        let ran = run(made.script(HOST), host, Trust::Unchecked, anchors);
        assert!(ran.opened.is_ok(), "{host}: {:?}", ran.opened);
        assert_eq!(ran.wire.host(), Some(HOST), "{host}");
    }
    for address in ["192.168.1.20", "192.168.1.20.", "::1", "[::1]", "2001:db8::1", "[2001:db8::1]"] {
        let ran = run(made.script(HOST), address, Trust::Unchecked, anchors);
        assert!(ran.opened.is_ok(), "{address}: {:?}", ran.opened);
        assert_eq!(ran.wire.host(), None, "{address}");
    }
}
