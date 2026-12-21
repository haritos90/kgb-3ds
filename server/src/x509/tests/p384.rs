//! ECDSA over P-384: real chains altered, keys made here.

use super::build::{Spec, TestKey, bit_string, integer, sequence};
use super::key::PublicKey;
use super::*;

const ECDSA_P384_SHA384: u16 = 0x0503;
const TRANSCRIPT: [u8; 32] = [0x3C; 32];
/// The order of P-384, which no scalar may reach.
const P384_ORDER: &str =
    "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973";
/// ecdsa-with-SHA1 and ecdsa-with-SHA512, as AlgorithmIdentifiers.
const ECDSA_SHA1: &[u8] = &[0x30, 0x09, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x01];
const ECDSA_SHA512: &[u8] = &[0x30, 0x0A, 0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x04];
const EC_KEY: &[u8] = &[0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
const P256_CURVE: &[u8] = &[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
const P384_CURVE: &[u8] = &[0x06, 0x05, 0x2B, 0x81, 0x04, 0x00, 0x22];
const HOST: &str = "files.example.com";

fn check(chain: &[&[u8]], host: &str, roots: &[Root<'_>]) -> Result<(), Refusal> {
    check_chain(chain, host, roots, &[], CAPTURED).map(|_| ())
}

/// The digits of a DER ECDSA signature's two scalars.
fn scalars(signature: &[u8]) -> [Vec<u8>; 2] {
    let mut fields = Cursor::new(cursor::only(signature, 0x30).unwrap().value).unwrap();
    let mut next = || fields.next().unwrap().unwrap().value.to_vec();
    [next(), next()]
}

#[test]
fn real_p384_links_pass_and_a_flipped_bit_refuses() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let [nightly_leaf, nightly_issuer, nightly_upper, ..] = certificates(NIGHTLY)[..] else { panic!("short chain") };
    let roots = roots();
    assert_eq!(check(&[leaf, issuer], "github.com", &roots), Ok(()));
    assert_eq!(check(&[nightly_leaf, nightly_issuer, nightly_upper], "nightly.link", &roots), Ok(()));
    for at in [4, 10, 30, 60, 90] {
        let mut flipped = split(issuer)[2].to_vec();
        flipped[at] ^= 0x01;
        assert_eq!(check(&[leaf, &resigned(issuer, &flipped)], "github.com", &roots), Err(Refusal::BadSignature));
        let mut flipped = split(nightly_leaf)[2].to_vec();
        flipped[at] ^= 0x01;
        let chain = [&resigned(nightly_leaf, &flipped)[..], nightly_issuer, nightly_upper];
        assert_eq!(check(&chain, "nightly.link", &roots), Err(Refusal::BadSignature), "{at}");
    }
}

#[test]
fn p384_scalars_of_zero_or_the_order_refuse() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let [first, second] = scalars(split(issuer)[2]);
    let order = hex(P384_ORDER);
    let mut below_order = order.clone();
    below_order[47] -= 1;
    let wide = [&[0x01][..], &[0; 48]].concat();
    let replacements: [(&[u8], &[u8]); 7] = [
        (&[0], &second),
        (&first, &[0]),
        (&order, &second),
        (&first, &order),
        (&below_order, &second),
        (&wide, &second),
        (&first, &wide),
    ];
    for (changed_first, changed_second) in replacements {
        let signature = sequence(&[&integer(changed_first), &integer(changed_second)]);
        let changed = resigned(issuer, &signature);
        assert_eq!(check(&[leaf, &changed], "github.com", &roots()), Err(Refusal::BadSignature));
    }
}

#[test]
fn a_p256_key_cannot_stand_for_a_p384_one() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let read = Certificate::read(issuer).unwrap();
    assert_eq!(read.key.algorithm, Algorithm::EcdsaP256);
    let p256_point = read.key.bytes;
    let [signed, _, signature] = split(issuer);
    let p384 = verifier(Algorithm::EcdsaP384);
    assert_eq!(p384.verify(p256_point, Scheme::Ecdsa(Hash::Sha384), signed, signature), Err(MALFORMED));
    let p384_root = Root::of(certificates(ROOTS)[2]).unwrap();
    let posing = sequence(&[&sequence(&[EC_KEY, P384_CURVE]), &bit_string(p256_point)]);
    let impostor = Root { subject: read.issuer, key: &posing, distrust_after: None, path_length: None };
    assert_eq!(PublicKey::read(impostor.key).unwrap().algorithm, Algorithm::EcdsaP384);
    assert_eq!(check(&[leaf, issuer], "github.com", &[impostor]), Err(MALFORMED));
    let p384_point = PublicKey::read(p384_root.key).unwrap().bytes;
    let posing = sequence(&[&sequence(&[EC_KEY, P256_CURVE]), &bit_string(p384_point)]);
    let p256 = verifier(PublicKey::read(&posing).unwrap().algorithm);
    assert_eq!(p256.verify(p384_point, Scheme::Ecdsa(Hash::Sha384), signed, signature), Err(MALFORMED));
}

#[test]
fn ecdsa_over_sha1_or_sha512_refuses_by_name_on_either_curve() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let roots = roots();
    for (algorithm, scheme) in [(ECDSA_SHA1, Scheme::Sha1), (ECDSA_SHA512, Scheme::Ecdsa(Hash::Sha512))] {
        let named = Err(Unsupported::Scheme(scheme).into());
        let by_p384 = with_field(issuer, ALGORITHM_FIELD, algorithm);
        assert_eq!(check(&[leaf, &by_p384], "github.com", &roots), named, "{scheme:?}");
        let by_p256 = with_field(leaf, ALGORITHM_FIELD, algorithm);
        assert_eq!(check(&[&by_p256, issuer], "github.com", &roots), named, "{scheme:?}");
    }
}

#[test]
fn a_p384_server_signature_passes_once() {
    let key = TestKey::p384(5);
    let leaf = LeafKey::copy(&PublicKey { algorithm: Algorithm::EcdsaP384, bytes: &key.public() }).unwrap();
    let signature = key.sign(&content(&TRANSCRIPT), Hash::Sha384);
    assert_eq!(check_certificate_verify(&leaf, ECDSA_P384_SHA384, &TRANSCRIPT, &signature), Ok(()));
    let moved = check_certificate_verify(&leaf, ECDSA_P384_SHA384, &[0x3D; 32], &signature);
    assert_eq!(moved, Err(Refusal::BadSignature));
    for at in [0, 5, 20, signature.len() - 1] {
        let mut flipped = signature.clone();
        flipped[at] ^= 0x01;
        let found = check_certificate_verify(&leaf, ECDSA_P384_SHA384, &TRANSCRIPT, &flipped);
        assert_eq!(found, Err(Refusal::BadSignature), "{at}");
    }
    let over_sha256 = key.sign(&content(&TRANSCRIPT), Hash::Sha256);
    let found = check_certificate_verify(&leaf, ECDSA_P384_SHA384, &TRANSCRIPT, &over_sha256);
    assert_eq!(found, Err(Refusal::BadSignature));
    for scheme in [0x0403, 0x0807, 0x0804] {
        let found = check_certificate_verify(&leaf, scheme, &TRANSCRIPT, &signature);
        assert_eq!(found, Err(Refusal::BadSignature), "{scheme:04x}");
    }
}

#[test]
fn p384_takes_sha384_and_sha256_and_names_sha512() {
    let (root_key, leaf_key) = (TestKey::p384(1), TestKey::p256(3));
    let root = Spec::authority("Test Root", "Test Root", &root_key).signed_by(&root_key);
    let roots = [Root::of(&root).unwrap()];
    for (hash, found) in [
        (Hash::Sha384, Ok(())),
        (Hash::Sha256, Ok(())),
        (Hash::Sha512, Err(Unsupported::Scheme(Scheme::Ecdsa(Hash::Sha512)).into())),
    ] {
        let mut leaf = Spec::leaf(HOST, "Test Root", &leaf_key);
        leaf.hash = hash;
        assert_eq!(check(&[&leaf.signed_by(&root_key)], HOST, &roots), found, "{hash:?}");
    }
}

/// Malleable signatures do no harm: none serves as an identifier.
#[test]
fn a_high_s_p384_signature_is_taken() {
    let key = TestKey::p384(5);
    let message = b"signed";
    let parsed = ::p384::ecdsa::Signature::from_der(&key.sign(message, Hash::Sha384)).unwrap();
    let (first, second) = parsed.split_scalars();
    let flipped = ::p384::ecdsa::Signature::from_scalars(first, -*second).unwrap().to_der();
    let p384 = verifier(Algorithm::EcdsaP384);
    assert_eq!(p384.verify(&key.public(), Scheme::Ecdsa(Hash::Sha384), message, flipped.as_bytes()), Ok(()));
}
