//! Real chains as servers sent them, and real chains altered.

use super::*;

/// The captured leaves' key usage identifier, and an unknown one.
const KEY_USAGE_ID: &[u8] = &[0x06, 0x03, 0x55, 0x1D, 0x0F];
const UNKNOWN_ID: &[u8] = &[0x06, 0x03, 0x55, 0x1D, 0x7F];
/// The E36 authority's Basic Constraints, and the same saying leaf.
const AUTHORITY_CONSTRAINTS: &[u8] = &[0x30, 0x06, 0x01, 0x01, 0xFF, 0x02, 0x01, 0x00];
const LEAF_CONSTRAINTS: &[u8] = &[0x30, 0x06, 0x01, 0x01, 0x00, 0x02, 0x01, 0x00];

fn check(chain: &[&[u8]], host: &str, roots: &[Root<'_>]) -> Result<(), Refusal> {
    check_chain(chain, host, roots, &[], CAPTURED).map(|_| ())
}

#[test]
fn every_captured_chain_passes_in_any_order() {
    let roots = roots();
    for (host, chain, leaf) in HOSTS {
        let mut sent = certificates(chain);
        assert_eq!(check_chain(&sent, host, &roots, &[], CAPTURED).map(|key| key.algorithm()), Ok(leaf), "{host}");
        assert_eq!(check(&sent, "files.example.com", &roots), Err(Refusal::WrongName), "{host}");
        sent[1..].reverse();
        assert_eq!(check(&sent, host, &roots), Ok(()), "{host} reversed");
    }
}

#[test]
fn every_captured_leaf_passes_with_its_issuer_as_root() {
    for (host, chain, leaf) in HOSTS {
        let key = check_chain(&certificates(chain), host, &issuer_as_root(chain), &[], CAPTURED);
        assert_eq!(key.map(|key| key.algorithm()), Ok(leaf), "{host}");
    }
}

#[test]
fn a_changed_signature_byte_is_refused() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let roots = issuer_as_root(GITHUB);
    let signature = Certificate::read(leaf).unwrap().signature;
    let start = leaf.len() - signature.len();
    for at in [start, start + 1, start + 3, start + 4, start + 20, start + 40, leaf.len() - 1] {
        let mut changed = leaf.to_vec();
        changed[at] ^= 0x01;
        assert_eq!(check(&[&changed, issuer], "github.com", &roots), Err(Refusal::BadSignature), "{at}");
    }
}

#[test]
fn a_changed_signed_byte_is_refused() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let changed = replaced(leaf, b"www.github.com", b"www.gitlab.com");
    assert_eq!(check(&[&changed, issuer], "www.gitlab.com", &issuer_as_root(GITHUB)), Err(Refusal::BadSignature));
}

#[test]
fn hosts_the_leaf_does_not_name_are_wrong_names() {
    let chain = certificates(GITHUB);
    let roots = issuer_as_root(GITHUB);
    for host in ["github.com", "www.github.com", "GitHub.COM"] {
        assert_eq!(check(&chain, host, &roots), Ok(()), "{host}");
    }
    let others = ["gitlab.com", "api.github.com", "evil-github.com", "github.com.example.com", "github.com.", ""];
    for host in others.into_iter().chain(["192.168.1.20", "github", "ww.github.com", "*.github.com"]) {
        assert_eq!(check(&chain, host, &roots), Err(Refusal::WrongName), "{host}");
    }
}

#[test]
fn a_wildcard_covers_one_leftmost_label() {
    let chain = certificates(GITHUB_API);
    let roots = issuer_as_root(GITHUB_API);
    for host in ["api.github.com", "uploads.github.com", "github.com"] {
        assert_eq!(check(&chain, host, &roots), Ok(()), "{host}");
    }
    for host in ["a.api.github.com", "api.github.com.example.com", "apigithub.com", ".github.com"] {
        assert_eq!(check(&chain, host, &roots), Err(Refusal::WrongName), "{host}");
    }
    let google = certificates(GOOGLE_APIS);
    let google_roots = issuer_as_root(GOOGLE_APIS);
    assert_eq!(check(&google, "storage.googleapis.com", &google_roots), Ok(()));
    for host in ["googleapis.com", "a.www.googleapis.com", "video.google.com"] {
        assert_eq!(check(&google, host, &google_roots), Err(Refusal::WrongName), "{host}");
    }
}

#[test]
fn an_expired_leaf_is_refused_against_a_later_floor() {
    let chain = certificates(GITHUB);
    let roots = issuer_as_root(GITHUB);
    let last = not_after(chain[0]);
    assert!(check_chain(&chain, "github.com", &roots, &[], last).is_ok());
    for floor in [last + 1, last + 86_400, u64::MAX] {
        assert_eq!(check_chain(&chain, "github.com", &roots, &[], floor).map(|_| ()), Err(Refusal::Expired), "{floor}");
    }
}

#[test]
fn an_unknown_critical_extension_is_refused() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let changed = replaced(leaf, KEY_USAGE_ID, UNKNOWN_ID);
    let refused = Err(Unsupported::CriticalExtension.into());
    assert_eq!(check(&[&changed, issuer], "github.com", &issuer_as_root(GITHUB)), refused);
    let changed_issuer = replaced(issuer, KEY_USAGE_ID, UNKNOWN_ID);
    assert_eq!(check(&[leaf, &changed_issuer], "github.com", &roots()), refused);
}

#[test]
fn an_issuer_that_is_no_authority_is_refused() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let demoted = replaced(issuer, AUTHORITY_CONSTRAINTS, LEAF_CONSTRAINTS);
    assert_eq!(check(&[leaf, &demoted], "github.com", &roots()), Err(Untrusted::NotAuthority.into()));
}

#[test]
fn a_root_outside_the_list_is_refused() {
    let chain = certificates(GITHUB);
    let is_sectigo = |root: &Root<'_>| root.subject.windows(7).any(|part| part == b"Sectigo");
    let others: Vec<Root<'_>> = roots().into_iter().filter(|root| !is_sectigo(root)).collect();
    assert_eq!(others.len(), 5);
    for listed in [&others[..], &[]] {
        assert_eq!(check(&chain, "github.com", listed), Err(Untrusted::NoRoot.into()));
        assert_eq!(check(&chain[..2], "github.com", listed), Err(Untrusted::NoRoot.into()));
    }
}

#[test]
fn a_root_with_the_issuers_name_but_another_key_is_refused() {
    let [_, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let impostor = Root { key: Root::of(certificates(GBATEMP)[1]).unwrap().key, ..Root::of(issuer).unwrap() };
    assert_eq!(check(&certificates(GITHUB), "github.com", &[impostor]), Err(Refusal::BadSignature));
}

#[test]
fn the_leaf_must_come_first() {
    let [leaf, issuer, top] = certificates(GITHUB)[..] else { panic!("not three") };
    let roots = issuer_as_root(GITHUB);
    for chain in [[issuer, leaf], [top, leaf]] {
        assert_eq!(check(&chain, "github.com", &roots), Err(Untrusted::Purpose.into()));
    }
}

#[test]
fn extra_certificates_in_any_order_or_twice_do_no_harm() {
    let [leaf, issuer, top] = certificates(GBATEMP)[..] else { panic!("not three") };
    let roots = issuer_as_root(GBATEMP);
    for chain in [&[leaf, top, issuer][..], &[leaf, issuer, issuer, top], &[leaf, top, top, issuer]] {
        assert_eq!(check(chain, "gbatemp.net", &roots), Ok(()));
    }
}
