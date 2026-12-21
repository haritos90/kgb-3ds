//! Encodings outside DER, and seeded runs of changed input.

use super::build::{Spec, TestKey, extension, seal, sequence, tlv};
use super::*;

const HOST: &str = "files.example.com";
const ROOT: &str = "Test Root";
const KEY_USAGE_ID: &[u8] = &[0x55, 0x1D, 0x0F];
const NAMES_ID: &[u8] = &[0x55, 0x1D, 0x11];
/// A private-use identifier for extensions nobody reads.
const UNREAD_ID: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x7F];
/// The made leaf's serial number, INTEGER 1.
const SERIAL: &[u8] = &[0x02, 0x01, 0x01];
/// Rounds of the seeded runs over captured chains.
const CHANGED_CHAINS: usize = 3_000;
const CHANGED_NEEDED_CHAINS: usize = 4_000;
const CHANGED_HOSTS: usize = 50_000;
/// Changed chains each host must see in the run.
const CHANGED_PER_HOST_MIN: usize = 50;
/// Bytes from the end where signatures lie.
const SIGNATURE_TAIL_BYTES: usize = 600;
/// Authorities that cross-signed roots some captured chains send.
const CROSS_SIGNERS: &str = include_str!("../fixtures/cross-signers.txt");
/// Hosts whose whole sent chain the named root needs.
const WHOLE_UNDER: [(&str, &str); 5] = [
    ("github.com", "USERTrust ECC"),
    ("api.github.com", "USERTrust ECC"),
    ("gitlab.com", "USERTrust RSA"),
    ("s3.amazonaws.com", "Starfield Services"),
    ("nightly.link", "ISRG Root X1"),
];

/// A host's chain, with roots that need every certificate sent.
struct Needed<'a> {
    host: &'static str,
    chain: Vec<&'static [u8]>,
    roots: Vec<Root<'a>>,
}

/// A root, `spec`'s signed part, and the root's key.
fn made(spec: impl FnOnce(&TestKey) -> Spec<'_>) -> (Vec<u8>, Vec<u8>, TestKey) {
    let (root_key, leaf_key) = (TestKey::p256(1), TestKey::p256(3));
    let root = Spec::authority(ROOT, ROOT, &root_key).signed_by(&root_key);
    let signed = spec(&leaf_key).signed(&root_key);
    (root, signed, root_key)
}

/// `signed` with `old` replaced, under a fresh two-byte length.
fn reheaded(signed: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let changed = replaced(signed, old, new);
    [&[0x30, 0x82][..], &((changed.len() - 4) as u16).to_be_bytes(), &changed[4..]].concat()
}

fn check_signed(root: &[u8], signed: &[u8], key: &TestKey) -> Result<(), Refusal> {
    let certificate = seal(signed, key, Hash::Sha256);
    check_chain(&[&certificate], HOST, &[Root::of(root).unwrap()], &[], CAPTURED).map(|_| ())
}

#[test]
fn non_minimal_and_indefinite_lengths_refuse_even_when_signed() {
    let (root, signed, key) = made(|key| Spec::leaf(HOST, ROOT, key));
    assert_eq!(check_signed(&root, &signed, &key), Ok(()));
    for serial in [&[0x02, 0x81, 0x01, 0x01][..], &[0x02, 0x80, 0x01, 0x00, 0x00]] {
        assert_eq!(check_signed(&root, &reheaded(&signed, SERIAL, serial), &key), Err(MALFORMED), "{serial:02x?}");
    }
}

#[test]
fn multi_byte_tags_refuse_even_when_signed() {
    let high_tagged = sequence(&[&[0x9F, 0x21, 0x01, 0x41], &tlv(0x82, HOST.as_bytes())]);
    let (root, signed, key) =
        made(|key| Spec::leaf(HOST, ROOT, key).without(NAMES_ID).with(extension(NAMES_ID, false, &high_tagged)));
    assert_eq!(check_signed(&root, &signed, &key), Err(MALFORMED));
    let (root, signed, key) = made(|key| Spec::leaf(HOST, ROOT, key));
    let long_version = reheaded(&signed, &[0xA0, 0x03, 0x02, 0x01, 0x02], &[0xBF, 0x00, 0x03, 0x02, 0x01, 0x02]);
    assert_eq!(check_signed(&root, &long_version, &key), Err(MALFORMED));
}

/// Lax forms a CA signed are taken: they decide nothing.
#[test]
fn lax_der_inside_signed_extensions_is_taken() {
    let explicit_false = sequence(&[&tlv(0x06, UNREAD_ID), &[0x01, 0x01, 0x00], &tlv(0x04, &[0x05, 0x00])]);
    let padded_usage = extension(KEY_USAGE_ID, true, &tlv(0x03, &[0, 0x80, 0x00]));
    let (root, signed, key) = made(|key| {
        let spec = Spec::leaf(HOST, ROOT, key).without(KEY_USAGE_ID).with(padded_usage);
        spec.with(explicit_false.clone()).with(explicit_false)
    });
    assert_eq!(check_signed(&root, &signed, &key), Ok(()));
}

/// Changes one certificate of `chain` by a random edit.
fn changed(random: &mut Random, chain: &[&[u8]]) -> (usize, Vec<Vec<u8>>) {
    let mut owned: Vec<Vec<u8>> = chain.iter().map(|certificate| certificate.to_vec()).collect();
    let at = random.below(owned.len());
    let target = &mut owned[at];
    match random.below(6) {
        0 => {
            for _ in 0..=random.below(4) {
                let byte = random.below(target.len());
                target[byte] = random.next() as u8;
            }
        }
        1 => target.truncate(random.below(target.len())),
        2 => {
            let byte = random.below(target.len());
            target.insert(byte, random.next() as u8);
        }
        3 => {
            let byte = random.below(target.len());
            target.remove(byte);
        }
        4 => {
            let byte = target.len() - 1 - random.below(SIGNATURE_TAIL_BYTES.min(target.len()));
            target[byte] ^= 1 << random.below(8);
        }
        _ => {
            let byte = random.below(target.len());
            target[byte] = [0x80, 0x81, 0x84, 0x85, 0xFF, 0x00, 0x1F, 0x9F][random.below(8)];
        }
    }
    (at, owned)
}

/// Catches changes the path needs; misses those it may skip.
#[test]
fn changed_real_chains_never_panic_nor_pass_unless_the_change_is_unneeded() {
    let roots = roots();
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let chains: Vec<(&str, Vec<&[u8]>)> = HOSTS.iter().map(|(host, chain, _)| (*host, certificates(chain))).collect();
    for round in 0..CHANGED_CHAINS {
        let (host, chain) = &chains[random.below(chains.len())];
        let (at, owned) = changed(&mut random, chain);
        if owned[at] == chain[at] {
            continue;
        }
        let sent: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
        if check_chain(&sent, host, &roots, &[], CAPTURED).is_ok() {
            let without: Vec<&[u8]> = (0..chain.len()).filter(|index| *index != at).map(|index| chain[index]).collect();
            // Skipped or wrongly taken: a pass here cannot say which.
            let is_unneeded = at > 0 && check_chain(&without, host, &roots, &[], CAPTURED).is_ok();
            assert!(is_unneeded, "round {round}: certificate {at} of {host} changed and passed");
        }
        if at == 0 {
            let issuer_roots = [Root::of(chain[1]).unwrap()];
            assert!(check_chain(&sent, host, &issuer_roots, &[], CAPTURED).is_err(), "round {round}");
        }
        for certificate in &sent {
            let _ = Root::of(certificate);
        }
    }
}

/// The root among `roots` whose subject holds `name`.
fn root_named<'a>(roots: &[Root<'a>], name: &str) -> Root<'a> {
    *roots.iter().find(|root| root.subject.windows(name.len()).any(|part| part == name.as_bytes())).unwrap()
}

/// Chains cut or rooted so every sent certificate is needed.
fn every_certificate_needed<'a>(signers: &[Root<'a>]) -> Vec<Needed<'a>> {
    let captured: Vec<Root<'a>> = roots();
    let all: Vec<Root<'a>> = captured.iter().chain(signers).copied().collect();
    let needed = |(host, chain, _): &(&'static str, &'static [u8], Algorithm)| {
        let chain = certificates(chain);
        if let Some((_, name)) = WHOLE_UNDER.iter().find(|(named, _)| named == host) {
            return Needed { host, chain, roots: vec![root_named(&all, name)] };
        }
        let last = chain.len() - 1;
        let is_whole = check_chain(&chain[..last], host, &captured, &[], CAPTURED).is_err();
        let chain = if is_whole { chain } else { chain[..last].to_vec() };
        Needed { host, chain, roots: captured.clone() }
    };
    HOSTS.iter().map(needed).collect()
}

fn cross_signers(der: &[u8]) -> Vec<Root<'_>> {
    certificates(der).into_iter().map(|signer| Root::of(signer).unwrap()).collect()
}

/// Cross-signed certificates included: every one is checked and needed.
#[test]
fn every_sent_certificate_verifies_where_the_path_needs_it() {
    let der = hex(&fixture_lines(CROSS_SIGNERS).collect::<String>());
    for Needed { host, chain, roots } in every_certificate_needed(&cross_signers(&der)) {
        assert!(check_chain(&chain, host, &roots, &[], CAPTURED).is_ok(), "{host}");
        for at in 0..chain.len() {
            let without: Vec<&[u8]> = (0..chain.len()).filter(|index| *index != at).map(|index| chain[index]).collect();
            assert!(check_chain(&without, host, &roots, &[], CAPTURED).is_err(), "{host}: certificate {at} not needed");
        }
    }
}

#[test]
fn changed_chains_never_pass_where_every_certificate_is_needed() {
    let der = hex(&fixture_lines(CROSS_SIGNERS).collect::<String>());
    let all = every_certificate_needed(&cross_signers(&der));
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let mut tried = vec![0; all.len()];
    for round in 0..CHANGED_NEEDED_CHAINS {
        let pick = random.below(all.len());
        let Needed { host, chain, roots } = &all[pick];
        let (at, owned) = changed(&mut random, chain);
        if owned[at] == chain[at] {
            continue;
        }
        tried[pick] += 1;
        let sent: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
        assert!(check_chain(&sent, host, roots, &[], CAPTURED).is_err(), "round {round}: certificate {at} of {host}");
    }
    assert!(tried.iter().all(|count| *count > CHANGED_PER_HOST_MIN), "{tried:?}");
}

#[test]
fn a_broken_cross_signed_certificate_matters_only_where_the_path_needs_it() {
    let der = hex(&fixture_lines(CROSS_SIGNERS).collect::<String>());
    let [leaf, issuer, cross_signed] = certificates(GITHUB)[..] else { panic!("not three") };
    let mut flipped = split(cross_signed)[2].to_vec();
    flipped[10] ^= 0x01;
    let broken = resigned(cross_signed, &flipped);
    assert_eq!(check_chain(&[leaf, issuer, &broken], "github.com", &roots(), &[], CAPTURED).map(|_| ()), Ok(()));
    let needing = [root_named(&cross_signers(&der), "USERTrust ECC")];
    assert!(check_chain(&[leaf, issuer, cross_signed], "github.com", &needing, &[], CAPTURED).is_ok());
    let found = check_chain(&[leaf, issuer, &broken], "github.com", &needing, &[], CAPTURED).map(|_| ());
    assert_eq!(found, Err(Refusal::BadSignature));
}

#[test]
fn random_hosts_and_names_never_panic_or_match_badly() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    let alphabet = b"aZ0-.*\0_:\xC3\xBC";
    for _ in 0..CHANGED_HOSTS {
        let host: Vec<u8> = (0..random.below(12)).map(|_| alphabet[random.below(alphabet.len())]).collect();
        let pattern: Vec<u8> = (0..random.below(12)).map(|_| alphabet[random.below(alphabet.len())]).collect();
        let Ok(host) = std::str::from_utf8(&host) else { continue };
        if host::check(Some(&tlv(0x82, &pattern)), host).is_ok() {
            assert!(!host.is_empty() && !host.contains(['*', '\0', '_', ':', 'ü']), "{host:?} {pattern:?}");
            assert!(!host.starts_with('.') && !host.ends_with('.') && !host.contains(".."), "{host:?}");
        }
    }
}
