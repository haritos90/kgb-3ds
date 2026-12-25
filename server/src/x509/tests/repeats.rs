//! What a repeated chain skips, and what it never does.

use super::build::{CLIENT_AUTH, KEY_CERT_SIGN, Spec, TestKey, basic_constraints, key_usage, names, purposes};
use super::refusals::rsa_key_info;
use super::*;
use crate::x509::kept::{Floors, KEPT_CHAINS};

const HOST: &str = "files.example.com";
const ROOT: &str = "Test Root";
const AUTHORITY: &str = "Test Authority";
const DAY: u64 = 86_400;
/// Bytes between two changed ones, coprime to any alignment.
const CHANGE_STEP: usize = 61;

fn captured() -> Roots<'static> {
    Roots::new(roots(), Vec::new())
}

/// One checked connection, kept as a proven one is.
fn connect(roots: &Roots<'_>, chain: &[&[u8]], host: &str, floor: u64) -> Result<Searched, Refusal> {
    let (checked, count) = searches(|| roots.check(chain, host, floor));
    let (_, passed) = checked?;
    passed.keep();
    assert_eq!(passed.searched() == Searched::Now, count == 1, "{host}: said what it did");
    Ok(passed.searched())
}

/// Keys of a root, an authority under it, a leaf.
struct Keys {
    root: TestKey,
    middle: TestKey,
    leaf: TestKey,
}

impl Keys {
    fn new() -> Keys {
        Keys { root: TestKey::p256(1), middle: TestKey::p256(2), leaf: TestKey::p256(3) }
    }

    fn root_certificate(&self) -> Vec<u8> {
        Spec::authority(ROOT, ROOT, &self.root).signed_by(&self.root)
    }

    fn middle_until(&self, not_after: u64) -> Vec<u8> {
        let spec = Spec::authority(AUTHORITY, ROOT, &self.middle);
        Spec { not_after, ..spec }.signed_by(&self.root)
    }

    fn leaf_until(&self, not_after: u64) -> Vec<u8> {
        Spec { not_after, ..Spec::leaf(HOST, AUTHORITY, &self.leaf) }.signed_by(&self.middle)
    }
}

#[test]
fn a_chain_that_passed_is_searched_once() {
    let roots = captured();
    for (host, chain, leaf) in HOSTS {
        let chain = certificates(chain);
        connect(&roots, &chain, host, CAPTURED).unwrap();
        for _ in 0..3 {
            let ((key, passed), count) = searches(|| roots.check(&chain, host, CAPTURED).unwrap());
            assert_eq!((passed.searched(), count, key.algorithm()), (Searched::Before, 0, leaf), "{host}");
            assert_eq!(Ok(key), check_chain(&chain, host, &roots.list, &[], CAPTURED), "{host}: the same key");
        }
    }
}

#[test]
fn a_kept_chain_still_checks_every_host() {
    let (roots, chain) = (captured(), certificates(GITHUB_CONTENT));
    assert_eq!(connect(&roots, &chain, "raw.githubusercontent.com", CAPTURED), Ok(Searched::Now));
    assert_eq!(connect(&roots, &chain, "release-assets.githubusercontent.com", CAPTURED), Ok(Searched::Before));
    for other in ["gitlab.com", "githubusercontent.com.example.com", "192.168.1.20", ""] {
        let (checked, count) = searches(|| connect(&roots, &chain, other, CAPTURED));
        assert_eq!((checked, count), (Err(Refusal::WrongName), 0), "{other}");
    }
}

/// Keeps `chain` as passed at every floor, whatever it holds.
fn keep_unasked(roots: &Roots<'_>, chain: &[&[u8]]) {
    let found = Some(Floors { from: 0, until: u64::MAX });
    Passed { kept: &roots.kept, chain: ChainHash::of(chain), found }.keep();
}

#[test]
fn a_kept_chain_still_passes_every_rule_but_the_search() {
    let keys = Keys::new();
    let (root, middle) = (keys.root_certificate(), keys.middle_until(CAPTURED + 99 * DAY));
    let leaf = || Spec::leaf(HOST, AUTHORITY, &keys.leaf);
    let sent = |chain: &[&[u8]], limited: Vec<&[u8]>| {
        let roots = Roots::new(vec![Root::of(&root).unwrap()], limited);
        keep_unasked(&roots, chain);
        connect(&roots, chain, HOST, CAPTURED)
    };
    let check = |leaf: Spec<'_>, limited: Vec<&[u8]>| sent(&[&leaf.signed_by(&keys.middle), &middle], limited);
    assert_eq!(check(leaf(), vec![]), Ok(Searched::Before));
    let good = leaf().signed_by(&keys.middle);
    let mut crowd = vec![middle.as_slice(); CHAIN_CERTS_MAX + 1];
    crowd[0] = &good;
    assert_eq!(sent(&crowd[..CHAIN_CERTS_MAX], vec![]), Ok(Searched::Before));
    assert_eq!(sent(&crowd, vec![]), Err(TOO_LARGE));
    let heavy = vec![0; CHAIN_BYTES_MAX];
    assert_eq!(sent(&[&good, &middle, &heavy], vec![]), Err(TOO_LARGE));
    assert_eq!(sent(&[&good[..good.len() - 1], &middle], vec![]), Err(Unsupported::Malformed.into()));
    let short = rsa_key_info(&[0xC1; 128], &[0x01, 0x00, 0x01]);
    assert_eq!(check(Spec { key_info: Some(short), ..leaf() }, vec![]), Err(RsaKey::ShortModulus.into()));
    let subject = Root::of(&middle).unwrap().subject;
    assert_eq!(check(leaf(), vec![subject]), Err(Unsupported::NameConstraints.into()));
    assert_eq!(check(Spec { not_after: CAPTURED - 1, ..leaf() }, vec![]), Err(Refusal::Expired));
    let refused: [(Vec<Vec<u8>>, Refusal); 4] = [
        (vec![names(&[HOST]), purposes(&[CLIENT_AUTH])], Untrusted::Purpose.into()),
        (vec![names(&[HOST]), basic_constraints(true, None)], Untrusted::Purpose.into()),
        (vec![names(&[HOST]), key_usage(KEY_CERT_SIGN)], Untrusted::KeyUsage.into()),
        (vec![names(&["other.example.com"])], Refusal::WrongName),
    ];
    for (extensions, refusal) in refused {
        assert_eq!(check(Spec { extensions, ..leaf() }, vec![]), Err(refusal));
    }
}

#[test]
fn a_chain_is_kept_only_when_asked_and_until_forgotten() {
    let (roots, chain) = (captured(), certificates(GITHUB));
    let check = || roots.check(&chain, "github.com", CAPTURED).unwrap().1;
    assert_eq!([check().searched(), check().searched()], [Searched::Now; 2], "a check alone keeps nothing");
    check().keep();
    let repeat = check();
    assert_eq!(repeat.searched(), Searched::Before);
    repeat.forget();
    assert_eq!(check().searched(), Searched::Now, "forgotten");
    // It was searched on no connection since: nothing to keep.
    repeat.keep();
    assert_eq!(check().searched(), Searched::Now);
    check().keep();
    roots.forget_all();
    assert_eq!(check().searched(), Searched::Now);
}

#[test]
fn a_changed_byte_in_any_certificate_answers_as_with_new_roots() {
    for (host, chain) in [("github.com", GITHUB), ("curl.se", CURL)] {
        let (roots, chain) = (captured(), certificates(chain));
        connect(&roots, &chain, host, CAPTURED).unwrap();
        for at in 0..chain.len() {
            for byte in (0..chain[at].len()).step_by(CHANGE_STEP) {
                let mut changed = chain[at].to_vec();
                changed[byte] ^= 1;
                let mut sent = chain.clone();
                sent[at] = &changed;
                let found = roots.check(&sent, host, CAPTURED).map(|(key, passed)| (key, passed.searched()));
                let expected = check_chain(&sent, host, &roots.list, &[], CAPTURED);
                assert_eq!(found, expected.map(|key| (key, Searched::Now)), "{host}: certificate {at}, byte {byte}");
                assert!(at != 0 || found.is_err(), "{host}: leaf byte {byte}");
            }
        }
        assert_eq!(connect(&roots, &chain, host, CAPTURED), Ok(Searched::Before), "{host}: left alone");
    }
}

#[test]
fn a_certificate_added_moved_or_left_out_is_another_chain() {
    let roots = captured();
    let [leaf, issuer, top] = certificates(GITHUB)[..] else { panic!("not three") };
    connect(&roots, &[leaf, issuer, top], "github.com", CAPTURED).unwrap();
    let extra = certificates(CURL)[1];
    let others: [&[&[u8]]; 5] =
        [&[leaf, issuer], &[leaf, top, issuer], &[leaf, issuer, top, top], &[leaf, issuer, top, extra], &[leaf, top]];
    for sent in others {
        let expected = check_chain(sent, "github.com", &roots.list, &[], CAPTURED).map(|_| Searched::Now);
        assert_eq!(connect(&roots, sent, "github.com", CAPTURED), expected, "{} sent", sent.len());
    }
    assert_eq!(connect(&roots, &[leaf], "github.com", CAPTURED), Err(Untrusted::NoRoot.into()));
}

#[test]
fn the_same_bytes_cut_elsewhere_are_another_chain() {
    let [leaf, issuer, top] = certificates(GITHUB)[..] else { panic!("not three") };
    let joined = [leaf, issuer, top].concat();
    let whole = ChainHash::of(&[leaf, issuer, top]);
    assert_eq!(whole, ChainHash::of(&[&joined[..leaf.len()], issuer, top]));
    let (first, second) = joined.split_at(leaf.len() + 1);
    let cuts: [&[&[u8]]; 5] = [
        &[&joined],
        &[first, second],
        &[leaf, &joined[leaf.len()..]],
        &[leaf, &[], issuer, top],
        &[leaf, issuer, top, &[]],
    ];
    for cut in cuts {
        assert_eq!(cut.concat(), joined);
        assert_ne!(ChainHash::of(cut), whole, "{} parts", cut.len());
    }
}

#[test]
fn a_kept_path_holds_until_the_first_of_its_certificates_ends() {
    let (keys, lower_key) = (Keys::new(), TestKey::p256(4));
    let root = keys.root_certificate();
    let (first, later) = (CAPTURED + 2 * DAY, CAPTURED + 9 * DAY);
    for [leaf_end, lower_end, middle_end] in [[first, later, later], [later, first, later], [later, later, first]] {
        let roots = Roots::new(vec![Root::of(&root).unwrap()], Vec::new());
        let leaf = Spec { not_after: leaf_end, ..Spec::leaf(HOST, "Test Lower", &keys.leaf) };
        let lower = Spec { not_after: lower_end, ..Spec::authority("Test Lower", AUTHORITY, &lower_key) };
        let (leaf, lower) = (leaf.signed_by(&lower_key), lower.signed_by(&keys.middle));
        let chain = [leaf.as_slice(), &lower, &keys.middle_until(middle_end)];
        assert_eq!(connect(&roots, &chain, HOST, CAPTURED), Ok(Searched::Now));
        assert_eq!(connect(&roots, &chain, HOST, first), Ok(Searched::Before));
        for floor in [first + 1, first + DAY, u64::MAX] {
            assert_eq!(connect(&roots, &chain, HOST, floor), Err(Refusal::Expired), "{floor}");
        }
    }
}

#[test]
fn a_kept_path_that_ended_gives_way_to_another_one() {
    let keys = Keys::new();
    let root = keys.root_certificate();
    let roots = Roots::new(vec![Root::of(&root).unwrap()], Vec::new());
    let (first_end, last_end) = (CAPTURED + DAY, CAPTURED + 5 * DAY);
    let (leaf, old, new) =
        (keys.leaf_until(CAPTURED + 9 * DAY), keys.middle_until(first_end), keys.middle_until(last_end));
    let chain = [leaf.as_slice(), &old, &new];
    assert_eq!(connect(&roots, &chain, HOST, CAPTURED), Ok(Searched::Now));
    assert_eq!(connect(&roots, &chain, HOST, first_end), Ok(Searched::Before));
    assert_eq!(connect(&roots, &chain, HOST, first_end + 1), Ok(Searched::Now), "through the later one");
    assert_eq!(connect(&roots, &chain, HOST, last_end), Ok(Searched::Before));
    // Before its search's floor a path vouches for nothing.
    assert_eq!(connect(&roots, &chain, HOST, first_end), Ok(Searched::Now));
    assert_eq!(connect(&roots, &chain, HOST, last_end + 1), Err(Refusal::Expired));
}

#[test]
fn a_refused_chain_is_refused_every_time() {
    let chain = certificates(GITHUB);
    let none = Roots::default();
    for _ in 0..3 {
        let (checked, count) = searches(|| none.check(&chain, "github.com", CAPTURED).map(|_| ()));
        assert_eq!((checked, count), (Err(Untrusted::NoRoot.into()), 1), "searched each time");
    }
}

#[test]
fn past_the_limit_the_chain_unused_longest_goes() {
    let keys = Keys::new();
    let root = keys.root_certificate();
    let roots = Roots::new(vec![Root::of(&root).unwrap()], Vec::new());
    let middle = keys.middle_until(CAPTURED + 99 * DAY);
    let leaves: Vec<Vec<u8>> = (0..=KEPT_CHAINS as u64).map(|at| keys.leaf_until(CAPTURED + (at + 1) * DAY)).collect();
    let ask = |at: usize| connect(&roots, &[&leaves[at], &middle], HOST, CAPTURED).unwrap();
    for at in 0..KEPT_CHAINS {
        assert_eq!(ask(at), Searched::Now);
    }
    // Used again, so the second is now the oldest.
    assert_eq!(ask(0), Searched::Before);
    assert_eq!(ask(KEPT_CHAINS), Searched::Now);
    for at in (2..=KEPT_CHAINS).chain([0]) {
        assert_eq!(ask(at), Searched::Before, "{at}");
    }
    assert_eq!(ask(1), Searched::Now, "it made room");
    assert_eq!(ask(2), Searched::Now, "as did the next");
}

#[test]
fn forgetting_one_chain_makes_room_and_keeps_the_others() {
    let keys = Keys::new();
    let root = keys.root_certificate();
    let roots = Roots::new(vec![Root::of(&root).unwrap()], Vec::new());
    let middle = keys.middle_until(CAPTURED + 99 * DAY);
    let leaves: Vec<Vec<u8>> = (0..=KEPT_CHAINS as u64).map(|at| keys.leaf_until(CAPTURED + (at + 1) * DAY)).collect();
    let ask = |at: usize| connect(&roots, &[&leaves[at], &middle], HOST, CAPTURED).unwrap();
    (0..KEPT_CHAINS).for_each(|at| assert_eq!(ask(at), Searched::Now));
    roots.check(&[&leaves[3], &middle], HOST, CAPTURED).unwrap().1.forget();
    assert_eq!(ask(KEPT_CHAINS), Searched::Now);
    for at in (0..=KEPT_CHAINS).filter(|at| *at != 3) {
        assert_eq!(ask(at), Searched::Before, "{at}");
    }
}

#[test]
fn two_connections_that_searched_at_once_keep_one_entry() {
    let keys = Keys::new();
    let root = keys.root_certificate();
    let roots = Roots::new(vec![Root::of(&root).unwrap()], Vec::new());
    let middle = keys.middle_until(CAPTURED + 99 * DAY);
    let leaves: Vec<Vec<u8>> = (0..KEPT_CHAINS as u64).map(|at| keys.leaf_until(CAPTURED + (at + 1) * DAY)).collect();
    let ask = |at: usize| connect(&roots, &[&leaves[at], &middle], HOST, CAPTURED).unwrap();
    (1..KEPT_CHAINS).for_each(|at| assert_eq!(ask(at), Searched::Now));
    let chain: [&[u8]; 2] = [&leaves[0], &middle];
    let both = [(); 2].map(|()| roots.check(&chain, HOST, CAPTURED).unwrap().1);
    for passed in both {
        assert_eq!(passed.searched(), Searched::Now);
        passed.keep();
    }
    (0..KEPT_CHAINS).for_each(|at| assert_eq!(ask(at), Searched::Before, "{at}"));
}

#[test]
fn a_chain_kept_under_other_roots_counts_for_nothing() {
    let (roots, chain) = (captured(), certificates(GITHUB));
    connect(&roots, &chain, "github.com", CAPTURED).unwrap();
    assert_eq!(connect(&roots, &chain, "github.com", CAPTURED), Ok(Searched::Before));
    assert_eq!(connect(&Roots::default(), &chain, "github.com", CAPTURED), Err(Untrusted::NoRoot.into()));
    assert_eq!(connect(&captured(), &chain, "github.com", CAPTURED), Ok(Searched::Now));
    let limited = vec![Root::of(chain[1]).unwrap().subject];
    let limiting = Roots::new(super::roots(), limited);
    assert_eq!(connect(&limiting, &chain, "github.com", CAPTURED), Err(Unsupported::NameConstraints.into()));
}
