//! Made chains, each breaking one rule, beside one keeping it.

use super::build::{
    CLIENT_AUTH, DIGITAL_SIGNATURE, KEY_CERT_SIGN, KEY_ENCIPHERMENT, SERVER_AUTH, Spec, TestKey, YEAR_SECONDS,
    basic_constraints, bit_string, extension, integer, key_usage, names, purposes, seal, sequence,
};
use super::key::PublicKey;
use super::prime::RSA_KEY;
use super::*;

const HOST: &str = "files.example.com";
const ROOT: &str = "Test Root";
const AUTHORITY: &str = "Test Authority";
const BASIC_CONSTRAINTS_ID: &[u8] = &[0x55, 0x1D, 0x13];
const KEY_USAGE_ID: &[u8] = &[0x55, 0x1D, 0x0F];
const PURPOSES_ID: &[u8] = &[0x55, 0x1D, 0x25];
const NAMES_ID: &[u8] = &[0x55, 0x1D, 0x11];
const UNKNOWN_ID: &[u8] = &[0x55, 0x1D, 0x7F];
/// A P-521 key's identifier, which no implementation takes.
const P521_KEY: &[u8] =
    &[0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x05, 0x2B, 0x81, 0x04, 0x00, 0x23];

/// The keys of one made chain: root, authority, leaf.
struct Keys {
    root: TestKey,
    authority: TestKey,
    leaf: TestKey,
}

fn p256_keys() -> Keys {
    Keys { root: TestKey::p256(1), authority: TestKey::p256(2), leaf: TestKey::p256(3) }
}

/// The self-signed root of `keys`.
fn root(keys: &Keys) -> Vec<u8> {
    Spec::authority(ROOT, ROOT, &keys.root).signed_by(&keys.root)
}

fn authority(keys: &Keys) -> Spec<'_> {
    Spec::authority(AUTHORITY, ROOT, &keys.authority)
}

fn leaf(keys: &Keys) -> Spec<'_> {
    Spec::leaf(HOST, AUTHORITY, &keys.leaf)
}

fn check(chain: &[&[u8]], root: &[u8]) -> Result<(), Refusal> {
    check_chain(chain, HOST, &[Root::of(root).unwrap()], &[], CAPTURED).map(|_| ())
}

/// Checks root, authority and leaf, each signed as usual.
fn check_made(keys: &Keys, authority: &Spec<'_>, leaf: &Spec<'_>) -> Result<(), Refusal> {
    check(&[&leaf.signed_by(&keys.authority), &authority.signed_by(&keys.root)], &root(keys))
}

#[test]
fn a_made_chain_passes_with_its_authorities_in_either_order() {
    let keys = p256_keys();
    let lower_key = TestKey::p256(4);
    let lower = Spec::authority("Test Lower", AUTHORITY, &lower_key).signed_by(&keys.authority);
    let upper = authority(&keys).signed_by(&keys.root);
    let leaf = Spec::leaf(HOST, "Test Lower", &keys.leaf).signed_by(&lower_key);
    assert_eq!(check(&[&leaf, &lower, &upper], &root(&keys)), Ok(()));
    assert_eq!(check(&[&leaf, &upper, &lower], &root(&keys)), Ok(()));
    assert_eq!(check(&[&leaf, &lower], &root(&keys)), Err(Untrusted::NoRoot.into()));
}

#[test]
fn ed25519_chains_pass_alone_and_mixed_with_p256() {
    let keys = Keys { root: TestKey::ed25519(1), authority: TestKey::ed25519(2), leaf: TestKey::ed25519(3) };
    let found = check_chain(
        &[&leaf(&keys).signed_by(&keys.authority), &authority(&keys).signed_by(&keys.root)],
        HOST,
        &[Root::of(&root(&keys)).unwrap()],
        &[],
        CAPTURED,
    );
    assert_eq!(found.unwrap().algorithm(), Algorithm::Ed25519);
    let mixed = Keys { root: TestKey::ed25519(1), authority: TestKey::p256(2), leaf: TestKey::ed25519(3) };
    assert_eq!(check_made(&mixed, &authority(&mixed), &leaf(&mixed)), Ok(()));
}

#[test]
fn a_leaf_cannot_sign_for_another_host() {
    let keys = p256_keys();
    let victim_key = TestKey::p256(5);
    let upper = authority(&keys).signed_by(&keys.root);
    let victim = Spec::leaf(HOST, "shop.example.com", &victim_key).signed_by(&keys.leaf);
    let leaf = Spec::leaf("shop.example.com", AUTHORITY, &keys.leaf);
    let signer = leaf.signed_by(&keys.authority);
    assert_eq!(check(&[&victim, &signer, &upper], &root(&keys)), Err(Untrusted::NotAuthority.into()));
    let unmarked = Spec::leaf("shop.example.com", AUTHORITY, &keys.leaf).without(BASIC_CONSTRAINTS_ID);
    let unmarked = unmarked.signed_by(&keys.authority);
    assert_eq!(check(&[&victim, &unmarked, &upper], &root(&keys)), Err(Untrusted::NotAuthority.into()));
    let promoted = Spec::authority("shop.example.com", AUTHORITY, &keys.leaf).signed_by(&keys.authority);
    assert_eq!(check(&[&victim, &promoted, &upper], &root(&keys)), Ok(()));
}

#[test]
fn an_authority_needs_certificate_signing_in_its_key_usage() {
    let keys = p256_keys();
    let signing_only = authority(&keys).without(KEY_USAGE_ID).with(key_usage(DIGITAL_SIGNATURE));
    assert_eq!(check_made(&keys, &signing_only, &leaf(&keys)), Err(Untrusted::KeyUsage.into()));
    let unstated = authority(&keys).without(KEY_USAGE_ID);
    assert_eq!(check_made(&keys, &unstated, &leaf(&keys)), Ok(()));
    let certificates_only = authority(&keys).without(KEY_USAGE_ID).with(key_usage(KEY_CERT_SIGN));
    assert_eq!(check_made(&keys, &certificates_only, &leaf(&keys)), Ok(()));
}

#[test]
fn a_leaf_needs_digital_signature_in_its_key_usage() {
    let keys = p256_keys();
    let enciphering = leaf(&keys).without(KEY_USAGE_ID).with(key_usage(KEY_ENCIPHERMENT));
    assert_eq!(check_made(&keys, &authority(&keys), &enciphering), Err(Untrusted::KeyUsage.into()));
    let both = leaf(&keys).without(KEY_USAGE_ID).with(key_usage(DIGITAL_SIGNATURE | KEY_ENCIPHERMENT));
    assert_eq!(check_made(&keys, &authority(&keys), &both), Ok(()));
    assert_eq!(check_made(&keys, &authority(&keys), &leaf(&keys).without(KEY_USAGE_ID)), Ok(()));
}

#[test]
fn path_length_counts_the_authorities_below() {
    let keys = p256_keys();
    let lower_key = TestKey::p256(4);
    let leaf = Spec::leaf(HOST, "Test Lower", &keys.leaf).signed_by(&lower_key);
    let chain_with = |upper_length: u8, lower_length: Option<u8>| {
        let upper = authority(&keys).without(BASIC_CONSTRAINTS_ID).with(basic_constraints(true, Some(upper_length)));
        let lower = Spec::authority("Test Lower", AUTHORITY, &lower_key);
        let lower = lower.without(BASIC_CONSTRAINTS_ID).with(basic_constraints(true, lower_length));
        check(&[&leaf, &lower.signed_by(&keys.authority), &upper.signed_by(&keys.root)], &root(&keys))
    };
    assert_eq!(chain_with(0, None), Err(Untrusted::PathLength.into()));
    assert_eq!(chain_with(1, Some(0)), Ok(()));
    assert_eq!(chain_with(9, None), Ok(()));
}

#[test]
fn purposes_must_include_tls_servers() {
    let keys = p256_keys();
    let client = leaf(&keys).without(PURPOSES_ID).with(purposes(&[CLIENT_AUTH]));
    assert_eq!(check_made(&keys, &authority(&keys), &client), Err(Untrusted::Purpose.into()));
    let both = leaf(&keys).without(PURPOSES_ID).with(purposes(&[CLIENT_AUTH, SERVER_AUTH]));
    assert_eq!(check_made(&keys, &authority(&keys), &both), Ok(()));
    assert_eq!(check_made(&keys, &authority(&keys), &leaf(&keys).without(PURPOSES_ID)), Ok(()));
    let client_authority = authority(&keys).with(purposes(&[CLIENT_AUTH]));
    assert_eq!(check_made(&keys, &client_authority, &leaf(&keys)), Err(Untrusted::Purpose.into()));
    let server_authority = authority(&keys).with(purposes(&[SERVER_AUTH]));
    assert_eq!(check_made(&keys, &server_authority, &leaf(&keys)), Ok(()));
}

#[test]
fn a_leaf_that_is_an_authority_is_refused() {
    let keys = p256_keys();
    let authority_leaf = leaf(&keys).without(BASIC_CONSTRAINTS_ID).with(basic_constraints(true, None));
    assert_eq!(check_made(&keys, &authority(&keys), &authority_leaf), Err(Untrusted::Purpose.into()));
}

#[test]
fn unknown_critical_extensions_are_refused_and_others_ignored() {
    let keys = p256_keys();
    let critical = extension(UNKNOWN_ID, true, &[0x05, 0x00]);
    let plain = extension(UNKNOWN_ID, false, &[0x05, 0x00]);
    let refused = Err(Unsupported::CriticalExtension.into());
    assert_eq!(check_made(&keys, &authority(&keys), &leaf(&keys).with(critical.clone())), refused);
    assert_eq!(check_made(&keys, &authority(&keys).with(critical), &leaf(&keys)), refused);
    assert_eq!(check_made(&keys, &authority(&keys).with(plain.clone()), &leaf(&keys).with(plain)), Ok(()));
}

#[test]
fn an_authority_expired_before_the_floor_is_refused() {
    let keys = p256_keys();
    let mut expired = authority(&keys);
    expired.not_after = CAPTURED - 1;
    assert_eq!(check_made(&keys, &expired, &leaf(&keys)), Err(Refusal::Expired));
    let mut last_day = authority(&keys);
    last_day.not_after = CAPTURED;
    assert_eq!(check_made(&keys, &last_day, &leaf(&keys)), Ok(()));
    let mut far = leaf(&keys);
    far.not_after = CAPTURED + 40 * YEAR_SECONDS;
    assert_eq!(check_made(&keys, &authority(&keys), &far), Ok(()));
}

#[test]
fn p256_takes_sha384_but_not_sha512() {
    let keys = p256_keys();
    let mut longer = leaf(&keys);
    longer.hash = Hash::Sha384;
    assert_eq!(check_made(&keys, &authority(&keys), &longer), Ok(()));
    longer.hash = Hash::Sha512;
    let named = Err(Unsupported::Scheme(Scheme::Ecdsa(Hash::Sha512)).into());
    assert_eq!(check_made(&keys, &authority(&keys), &longer), named);
}

#[test]
fn a_signature_claimed_by_another_kind_of_key_is_refused() {
    let keys = Keys { root: TestKey::p256(1), authority: TestKey::ed25519(2), leaf: TestKey::p256(3) };
    let claimed = TestKey::p256(9);
    let signed = leaf(&keys).signed(&claimed);
    let mislabelled = sequence(&[
        &signed,
        &claimed.algorithm(Hash::Sha256),
        &bit_string(&keys.authority.sign(&signed, Hash::Sha256)),
    ]);
    let upper = authority(&keys).signed_by(&keys.root);
    assert_eq!(check(&[&mislabelled, &upper], &root(&keys)), Err(Refusal::BadSignature));
}

#[test]
fn the_outer_algorithm_must_match_the_signed_one() {
    let keys = p256_keys();
    let signed = leaf(&keys).signed(&keys.authority);
    let signature = keys.authority.sign(&signed, Hash::Sha256);
    let relabelled = sequence(&[&signed, &keys.authority.algorithm(Hash::Sha384), &bit_string(&signature)]);
    assert_eq!(check(&[&relabelled, &authority(&keys).signed_by(&keys.root)], &root(&keys)), Err(MALFORMED));
}

#[test]
fn only_version_3_certificates_are_read() {
    let keys = p256_keys();
    let upper = authority(&keys).signed_by(&keys.root);
    let signed = leaf(&keys).signed(&keys.authority);
    let version_2 = replaced(&signed, &[0xA0, 0x03, 0x02, 0x01, 0x02], &[0xA0, 0x03, 0x02, 0x01, 0x01]);
    let version_1 = replaced(&signed, &[0xA0, 0x03, 0x02, 0x01, 0x02], &[]);
    let version_1 = [&[0x30, 0x82], &((version_1.len() - 4) as u16).to_be_bytes()[..], &version_1[4..]].concat();
    for older in [version_2, version_1] {
        let older = seal(&older, &keys.authority, Hash::Sha256);
        assert_eq!(check(&[&older, &upper], &root(&keys)), Err(MALFORMED));
    }
}

#[test]
fn a_repeated_extension_is_refused() {
    let keys = p256_keys();
    let twice = leaf(&keys).with(names(&[HOST]));
    assert_eq!(check_made(&keys, &authority(&keys), &twice), Err(MALFORMED));
    let constraints_twice = authority(&keys).with(basic_constraints(true, None));
    assert_eq!(check_made(&keys, &constraints_twice, &leaf(&keys)), Err(MALFORMED));
}

#[test]
fn the_signature_budget_ends_a_search_through_looping_authorities() {
    let keys = p256_keys();
    let looping = Spec::authority("Loop", "Loop", &keys.authority).signed_by(&keys.authority);
    let leaf = Spec::leaf(HOST, "Loop", &keys.leaf).signed_by(&keys.authority);
    let mut chain: Vec<&[u8]> = vec![&leaf];
    chain.extend([&looping[..]; CHAIN_CERTS_MAX - 1]);
    assert_eq!(check(&chain, &root(&keys)), Err(TOO_LARGE));
    assert_eq!(check(&chain[..3], &root(&keys)), Err(Untrusted::NoRoot.into()));
}

#[test]
fn an_authority_with_an_unknown_kind_of_key_refuses_as_other() {
    let keys = p256_keys();
    let mut upper = authority(&keys);
    upper.key_info = Some(sequence(&[&sequence(&[P521_KEY]), &bit_string(&[0x04; 133])]));
    let upper = upper.signed_by(&keys.root);
    let found = check(&[&leaf(&keys).signed_by(&keys.authority), &upper], &root(&keys));
    assert_eq!(found, Err(Unsupported::Algorithm(Algorithm::Other).into()));
}

/// An RSAPublicKey of a `bytes`-long modulus and three-byte exponent.
fn rsa_key_info(bytes: usize, exponent: [u8; 3]) -> Vec<u8> {
    let modulus = [&[0xC1][..], &vec![0x5A; bytes - 2], &[0x01]].concat();
    sequence(&[&sequence(&[RSA_KEY]), &bit_string(&sequence(&[&integer(&modulus), &integer(&exponent)]))])
}

#[test]
fn a_leaf_rsa_key_is_checked_with_the_chain_and_kept_up_to_4096_bits() {
    let keys = p256_keys();
    let with_key = |key_info: Vec<u8>| {
        let mut rsa_leaf = leaf(&keys);
        rsa_leaf.key_info = Some(key_info);
        let chain = [rsa_leaf.signed_by(&keys.authority), authority(&keys).signed_by(&keys.root)];
        check_chain(&[&chain[0], &chain[1]], HOST, &[Root::of(&root(&keys)).unwrap()], &[], CAPTURED)
    };
    let largest = rsa_key_info(512, [0x01, 0xFF, 0xFF]);
    assert_eq!(PublicKey::read(&largest).unwrap().bytes.len(), LEAF_KEY_BYTES);
    assert_eq!(with_key(largest).map(|key| key.algorithm()), Ok(Algorithm::Rsa));
    let short = Err(RsaKey::ShortModulus.into());
    assert_eq!(with_key(rsa_key_info(128, [0x01, 0x00, 0x01])).map(|key| key.algorithm()), short);
    let even = Err(RsaKey::EvenExponent.into());
    assert_eq!(with_key(rsa_key_info(256, [0x01, 0x00, 0x00])).map(|key| key.algorithm()), even);
}

#[test]
fn a_leaf_key_too_long_to_keep_refuses_as_its_algorithm() {
    let keys = p256_keys();
    let mut other_leaf = leaf(&keys);
    other_leaf.key_info = Some(sequence(&[&sequence(&[P521_KEY]), &bit_string(&[0x04; LEAF_KEY_BYTES + 1])]));
    let other_leaf = other_leaf.signed_by(&keys.authority);
    let found = check(&[&other_leaf, &authority(&keys).signed_by(&keys.root)], &root(&keys));
    assert_eq!(found, Err(Unsupported::Algorithm(Algorithm::Other).into()));
}

#[test]
fn the_subjects_common_name_never_stands_for_a_name() {
    let keys = p256_keys();
    let renamed = leaf(&keys).without(NAMES_ID).with(names(&["other.example.com"]));
    assert_eq!(check_made(&keys, &authority(&keys), &renamed), Err(Refusal::WrongName));
    let unnamed = leaf(&keys).without(NAMES_ID);
    assert_eq!(check_made(&keys, &authority(&keys), &unnamed), Err(Refusal::WrongName));
}
