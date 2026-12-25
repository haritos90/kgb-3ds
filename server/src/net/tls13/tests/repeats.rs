//! Later connections to a server whose chain passed before.

use embedded_tls::blocking::{CertificateEntryRef, CertificateRef, CertificateVerifyRef, TlsVerifier};
use embedded_tls::{SignatureScheme, TlsError};
use sha2::{Digest, Sha256};

use super::super::{Anchors, Checker, Suite, Unopened};
use super::checks::{MIDDLE, Made, Ran, leaf_key, run};
use super::server::{PROOF, Script, Step};
use crate::homebrew::fetch::Trust;
use crate::net::tls12::tests::server::HOST;
use crate::x509::tests::build::{Spec, TestKey};
use crate::x509::tests::{CAPTURED, content, searches};
use crate::x509::{Hash, Refusal, Roots, Searched, Untrusted};

const CHECKED: [Trust; 2] = [Trust::Public, Trust::Proven];
const WRONG_FINISHED: [Step; 4] = [Step::Extensions, Step::Certificate(&[]), Step::Verify, Step::FinishedWrong];
const DAY: u64 = 86_400;

/// One connection: how it went, and its path searches.
fn connect(roots: &Roots<'_>, script: Script, trust: Trust) -> (Ran, usize) {
    searches(|| run(script, HOST, trust, Anchors { roots, floor: CAPTURED }))
}

/// A connection that must pass; when its chain was searched.
fn passes(roots: &Roots<'_>, script: Script, trust: Trust) -> Searched {
    let (ran, count) = connect(roots, script, trust);
    let Ok(Some(Ok(searched))) = ran.opened else { panic!("{trust:?}: {:?}", ran.opened) };
    assert!(ran.has_finished());
    assert_eq!(count, usize::from(searched == Searched::Now), "{trust:?}: said what it did");
    searched
}

/// A connection that must be refused, before Finished if public.
fn refused(roots: &Roots<'_>, script: Script, trust: Trust, refusal: Refusal) {
    let (ran, _) = connect(roots, script, trust);
    match trust {
        Trust::Public => {
            assert!(matches!(ran.opened, Err(Unopened::Certificate(found)) if found == refusal), "{:?}", ran.opened);
            assert!(ran.has_refused() && !ran.has_finished());
        }
        _ => assert!(matches!(ran.opened, Ok(Some(Err(found))) if found == refusal), "{:?}", ran.opened),
    }
}

/// The host's chain under a certificate the site renewed.
fn renewed(made: &Made) -> Script {
    let key = leaf_key();
    let (chain, key) = made.chain_of(&Spec { not_after: CAPTURED + 99 * DAY, ..Spec::leaf(HOST, MIDDLE, &key) });
    Script::new(chain, key)
}

#[test]
fn a_repeated_connection_proves_itself_without_a_search() {
    let made = Made::new();
    for (first, second) in CHECKED.into_iter().flat_map(|first| CHECKED.map(|second| (first, second))) {
        let roots = made.anchors();
        assert_eq!(passes(&roots, made.script(HOST), first), Searched::Now);
        assert_eq!(passes(&roots, made.script(HOST), second), Searched::Before, "{first:?}, then {second:?}");
        assert_eq!(passes(&roots, made.script(HOST), first), Searched::Before);
    }
}

#[test]
fn an_unchecked_connection_keeps_nothing() {
    let made = Made::new();
    let roots = made.anchors();
    let (ran, count) = connect(&roots, made.script(HOST), Trust::Unchecked);
    assert!(matches!(ran.opened, Ok(None)) && count == 0, "{:?}", ran.opened);
    assert_eq!(passes(&roots, made.script(HOST), Trust::Public), Searched::Now);
}

#[test]
fn a_kept_chain_shown_by_another_key_is_refused_and_forgotten() {
    let made = Made::new();
    let forged = || Script::new(made.chain(HOST).0, TestKey::p256(8));
    let stale = || made.script(HOST).steps(&[PROOF[0], PROOF[1], Step::VerifyStale, Step::Finished]);
    let unsigned = || made.script(HOST).steps(&[PROOF[0], PROOF[1], Step::Finished]);
    let cases: [(&dyn Fn() -> Script, Refusal); 3] =
        [(&forged, Refusal::BadSignature), (&stale, Refusal::BadSignature), (&unsigned, Refusal::NoCertificate)];
    for (serve, refusal) in cases {
        for trust in CHECKED {
            let roots = made.anchors();
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Now);
            refused(&roots, serve(), trust, refusal);
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Now, "{refusal:?}: searched again");
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Before);
        }
    }
}

#[test]
fn a_kept_chain_is_forgotten_after_a_wrong_or_missing_finished() {
    let made = Made::new();
    for trust in CHECKED {
        let roots = made.anchors();
        for steps in [&WRONG_FINISHED[..], &PROOF[..3]] {
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Now);
            let (ran, count) = connect(&roots, made.script(HOST).steps(steps), trust);
            assert!(matches!(ran.opened, Err(Unopened::Failed(_))) && count == 0, "{:?}", ran.opened);
            assert!(!ran.has_finished());
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Now, "{trust:?}: searched again");
            roots.forget_all();
        }
    }
}

#[test]
fn a_chain_is_not_kept_from_a_connection_that_failed() {
    let made = Made::new();
    let forged = || Script::new(made.chain(HOST).0, TestKey::p256(8));
    for trust in CHECKED {
        let roots = made.anchors();
        refused(&roots, forged(), trust, Refusal::BadSignature);
        let (ran, _) = connect(&roots, made.script(HOST).steps(&WRONG_FINISHED), trust);
        assert!(matches!(ran.opened, Err(Unopened::Failed(TlsError::InvalidSignature))), "{:?}", ran.opened);
        assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Now, "{trust:?}");
    }
}

#[test]
fn a_chain_counts_for_other_connections_only_once_its_own_opened() {
    let made = Made::new();
    let roots = made.anchors();
    let (chain, key) = made.chain(HOST);
    let sent: Vec<&[u8]> = chain.iter().map(Vec::as_slice).collect();
    let other = || roots.check(&sent, HOST, CAPTURED).unwrap().1.searched();
    let mut certificate = CertificateRef::with_context(&[]);
    sent.iter().for_each(|bytes| certificate.add(CertificateEntryRef::X509(bytes)).unwrap());
    let transcript = Sha256::new_with_prefix(b"the handshake so far");
    let signature = key.sign(&content(&transcript.clone().finalize()), Hash::Sha256);
    let verify =
        CertificateVerifyRef { signature_scheme: SignatureScheme::EcdsaSecp256r1Sha256, signature: &signature };
    let mut checker = Checker::new(HOST, Anchors { roots: &roots, floor: CAPTURED }, true);
    TlsVerifier::<Suite>::verify_certificate(&mut checker, &transcript, certificate).unwrap();
    assert_eq!(other(), Searched::Now, "only its certificate came");
    TlsVerifier::<Suite>::verify_signature(&mut checker, verify).unwrap();
    TlsVerifier::<Suite>::verify_finished(&mut checker).unwrap();
    assert_eq!((checker.verdict(), other()), (Ok(Searched::Now), Searched::Now), "its Finished may still be wrong");
    checker.settle(true);
    assert_eq!(other(), Searched::Before);
    checker.settle(false);
    assert_eq!(other(), Searched::Now);
}

#[test]
fn a_renewed_certificate_is_searched_at_once_and_kept_beside_the_old_one() {
    let made = Made::new();
    for trust in CHECKED {
        let roots = made.anchors();
        assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Now);
        assert_eq!(passes(&roots, renewed(&made), trust), Searched::Now, "on the same connection");
        for _ in 0..2 {
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Before, "the old one");
            assert_eq!(passes(&roots, renewed(&made), trust), Searched::Before, "the new one");
        }
    }
}

#[test]
fn a_changed_chain_that_fails_is_refused_as_ever_and_leaves_the_kept_one() {
    let made = Made::new();
    let orphan = || Script::new(vec![Spec::leaf(HOST, "Nobody", &leaf_key()).signed_by(&TestKey::p256(5))], leaf_key());
    let resigned = || Script::new(vec![Spec::leaf(HOST, MIDDLE, &leaf_key()).signed_by(&TestKey::p256(5))], leaf_key());
    let mut flipped = made.chain(HOST).0;
    *flipped[0].last_mut().unwrap() ^= 1;
    let flipped = || Script::new(flipped.clone(), leaf_key());
    let no_root = Refusal::UnknownAuthority(Untrusted::NoRoot);
    let cases: [(&dyn Fn() -> Script, Refusal); 4] = [
        (&orphan, no_root),
        (&resigned, no_root),
        (&flipped, Refusal::BadSignature),
        (&|| made.script("mirror.example.org"), Refusal::WrongName),
    ];
    for (serve, refusal) in cases {
        for trust in CHECKED {
            let roots = made.anchors();
            refused(&roots, serve(), trust, refusal);
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Now);
            refused(&roots, serve(), trust, refusal);
            refused(&roots, serve(), trust, refusal);
            assert_eq!(passes(&roots, made.script(HOST), trust), Searched::Before, "{refusal:?}: left alone");
        }
    }
}
