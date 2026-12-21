//! A carried root's own limits, and the subjects NSS limits.

use super::build::{Spec, TestKey, YEAR_SECONDS, basic_constraints};
use super::*;

const HOST: &str = "files.example.com";
const ROOT: &str = "Test Root";
const UPPER: &str = "Test Upper";
const LOWER: &str = "Test Lower";
const BASIC_CONSTRAINTS_ID: &[u8] = &[0x55, 0x1D, 0x13];
const DAY: u64 = 86_400;
/// A root's distrust date, a month before the capture.
const DISTRUSTED: u64 = CAPTURED - 30 * DAY;

/// A root, two authorities under it, and a leaf's key.
struct Keys {
    root: TestKey,
    upper: TestKey,
    lower: TestKey,
    leaf: TestKey,
}

fn keys() -> Keys {
    Keys { root: TestKey::p256(1), upper: TestKey::p256(2), lower: TestKey::p256(4), leaf: TestKey::p256(3) }
}

/// The root of `keys`, its own path length as given.
fn root(keys: &Keys, path_length: Option<u8>) -> Vec<u8> {
    let spec = Spec::authority(ROOT, ROOT, &keys.root).without(BASIC_CONSTRAINTS_ID);
    spec.with(basic_constraints(true, path_length)).signed_by(&keys.root)
}

/// A leaf, then `depth` authorities up to the root.
fn chain(keys: &Keys, depth: usize, leaf: &Spec<'_>) -> Vec<Vec<u8>> {
    let upper = Spec::authority(UPPER, ROOT, &keys.upper).signed_by(&keys.root);
    let lower = Spec::authority(LOWER, UPPER, &keys.lower).signed_by(&keys.upper);
    let signer = [&keys.root, &keys.upper, &keys.lower][depth];
    [vec![leaf.signed_by(signer)], vec![lower, upper].split_off(2 - depth)].concat()
}

fn leaf(keys: &Keys, depth: usize) -> Spec<'_> {
    Spec::leaf(HOST, [ROOT, UPPER, LOWER][depth], &keys.leaf)
}

fn check(chain: &[Vec<u8>], root: Root<'_>) -> Result<(), Refusal> {
    check_limited(chain, root, &[])
}

/// `check`, with subjects whose names NSS limits.
fn check_limited(chain: &[Vec<u8>], root: Root<'_>, limited: &[&[u8]]) -> Result<(), Refusal> {
    let chain: Vec<&[u8]> = chain.iter().map(Vec::as_slice).collect();
    check_chain(&chain, HOST, &[root], limited, CAPTURED).map(|_| ())
}

#[test]
fn a_roots_own_path_length_counts_the_authorities_below_it() {
    let keys = keys();
    for (most, depth) in [(0, 0), (0, 1), (1, 1), (1, 2), (2, 2)] {
        let certificate = root(&keys, Some(most));
        let carried = Root::of(&certificate).unwrap();
        assert_eq!(carried.path_length, Some(u32::from(most)));
        let checked = check(&chain(&keys, depth, &leaf(&keys, depth)), carried);
        let expected = if depth > usize::from(most) { Err(Untrusted::PathLength.into()) } else { Ok(()) };
        assert_eq!(checked, expected, "length {most}, {depth} below");
    }
    let unlimited = root(&keys, None);
    assert_eq!(check(&chain(&keys, 2, &leaf(&keys, 2)), Root::of(&unlimited).unwrap()), Ok(()));
    // Carried as listed, whatever the certificate says.
    let listed = Root { path_length: Some(1), ..Root::of(&unlimited).unwrap() };
    assert_eq!(check(&chain(&keys, 2, &leaf(&keys, 2)), listed), Err(Untrusted::PathLength.into()));
}

#[test]
fn a_distrusted_root_refuses_leaves_issued_after_its_date() {
    let keys = keys();
    let certificate = root(&keys, None);
    let distrusted = Root { distrust_after: Some(DISTRUSTED), ..Root::of(&certificate).unwrap() };
    for depth in [0, 1, 2] {
        for (issued, expected) in [
            (DISTRUSTED - DAY, Ok(())),
            (DISTRUSTED, Ok(())),
            (DISTRUSTED + 1, Err(Untrusted::Distrusted.into())),
            (CAPTURED - DAY, Err(Untrusted::Distrusted.into())),
        ] {
            let leaf = Spec { not_before: issued, ..leaf(&keys, depth) };
            assert_eq!(check(&chain(&keys, depth, &leaf), distrusted), expected, "issued {issued}, {depth} below");
        }
    }
    // Only the leaf's start counts, not an authority's.
    let early = Spec { not_before: DISTRUSTED - YEAR_SECONDS, ..leaf(&keys, 1) };
    let upper = Spec { not_before: DISTRUSTED + DAY, ..Spec::authority(UPPER, ROOT, &keys.upper) };
    let chain = [early.signed_by(&keys.upper), upper.signed_by(&keys.root)];
    assert_eq!(check(&chain, distrusted), Ok(()));
    let trusted = Root::of(&certificate).unwrap();
    let late = Spec { not_before: CAPTURED - DAY, ..leaf(&keys, 0) };
    assert_eq!(check(&[late.signed_by(&keys.root)], trusted), Ok(()));
}

#[test]
fn a_sent_authority_with_a_subject_nss_limits_is_refused_at_every_depth() {
    let keys = keys();
    let certificate = root(&keys, None);
    let carried = Root::of(&certificate).unwrap();
    for depth in [1, 2] {
        let chain = chain(&keys, depth, &leaf(&keys, depth));
        assert_eq!(check_limited(&chain, carried, &[]), Ok(()));
        for authority in &chain[1..] {
            let subject = Root::of(authority).unwrap().subject;
            let refused = Err(Unsupported::NameConstraints.into());
            assert_eq!(check_limited(&chain, carried, &[b"\x30\x00", subject]), refused, "{depth} below");
            for at in 0..subject.len() {
                let mut changed = subject.to_vec();
                changed[at] ^= 1;
                assert_eq!(check_limited(&chain, carried, &[&changed]), Ok(()), "{depth} below, byte {at}");
            }
        }
    }
}
