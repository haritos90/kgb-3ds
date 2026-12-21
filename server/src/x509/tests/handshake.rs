//! CertificateVerify by the leaf's key, and the signature trait alone.

use super::build::{TestKey, integer, sequence};
use super::key::PublicKey;
use super::*;

const ECDSA_P256_SHA256: u16 = 0x0403;
const ECDSA_P384_SHA384: u16 = 0x0503;
const ED25519: u16 = 0x0807;
const RSA_PSS_RSAE_SHA256: u16 = 0x0804;
const TRANSCRIPT: [u8; 32] = [0x5A; 32];
/// Published Ed25519 test vector: key, empty message, signature.
const VECTOR_KEY: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const VECTOR_SIGNATURE: &str = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
                                5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b";
/// The order of P-256, which no scalar may reach.
const P256_ORDER: &str = "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551";
/// The order of Ed25519's group, little-endian as signatures carry it.
const ED25519_ORDER: &str = "edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010";

fn leaf_key(key: &TestKey, algorithm: Algorithm) -> LeafKey {
    LeafKey::copy(&PublicKey { algorithm, bytes: &key.public() }).unwrap()
}

#[test]
fn a_p256_server_signature_passes_once() {
    let key = TestKey::p256(3);
    let leaf = leaf_key(&key, Algorithm::EcdsaP256);
    let signature = key.sign(&content(&TRANSCRIPT), Hash::Sha256);
    assert_eq!(check_certificate_verify(&leaf, ECDSA_P256_SHA256, &TRANSCRIPT, &signature), Ok(()));
    assert_eq!(check_certificate_verify(&leaf, ECDSA_P256_SHA256, &[0x5B; 32], &signature), Err(Refusal::BadSignature));
    for at in [0, 3, 10, signature.len() - 1] {
        let mut changed = signature.clone();
        changed[at] ^= 0x01;
        assert_eq!(
            check_certificate_verify(&leaf, ECDSA_P256_SHA256, &TRANSCRIPT, &changed),
            Err(Refusal::BadSignature)
        );
    }
    let over_sha384 = key.sign(&content(&TRANSCRIPT), Hash::Sha384);
    assert_eq!(
        check_certificate_verify(&leaf, ECDSA_P256_SHA256, &TRANSCRIPT, &over_sha384),
        Err(Refusal::BadSignature)
    );
    assert_eq!(check_certificate_verify(&leaf, ECDSA_P256_SHA256, &TRANSCRIPT, &[]), Err(Refusal::BadSignature));
}

#[test]
fn a_sha384_suite_transcript_is_taken_and_other_lengths_refused() {
    let key = TestKey::p256(3);
    let leaf = leaf_key(&key, Algorithm::EcdsaP256);
    let transcript = [0x33; 48];
    let signature = key.sign(&content(&transcript), Hash::Sha256);
    assert_eq!(check_certificate_verify(&leaf, ECDSA_P256_SHA256, &transcript, &signature), Ok(()));
    for length in [0, 31, 33, 47, 64, 200] {
        let found = check_certificate_verify(&leaf, ECDSA_P256_SHA256, &vec![0x33; length], &signature);
        assert_eq!(found, Err(MALFORMED), "{length}");
    }
}

#[test]
fn a_scheme_for_another_kind_of_key_is_refused() {
    let key = TestKey::p256(3);
    let leaf = leaf_key(&key, Algorithm::EcdsaP256);
    let signature = key.sign(&content(&TRANSCRIPT), Hash::Sha384);
    for scheme in [ECDSA_P384_SHA384, ED25519, RSA_PSS_RSAE_SHA256] {
        assert_eq!(check_certificate_verify(&leaf, scheme, &TRANSCRIPT, &signature), Err(Refusal::BadSignature));
    }
}

#[test]
fn schemes_outside_tls_1_3_servers_are_unsupported() {
    let key = TestKey::p256(3);
    let leaf = leaf_key(&key, Algorithm::EcdsaP256);
    let signature = key.sign(&content(&TRANSCRIPT), Hash::Sha256);
    let other = Err(Unsupported::Algorithm(Algorithm::Other).into());
    for scheme in [0x0401, 0x0501, 0x0601, 0x0201, 0x0203, 0x0603, 0x0808, 0x0809, 0x0000, 0xFFFF] {
        assert_eq!(check_certificate_verify(&leaf, scheme, &TRANSCRIPT, &signature), other, "{scheme:04x}");
    }
}

#[test]
fn an_ed25519_server_signature_passes_once() {
    let key = TestKey::ed25519(3);
    let leaf = leaf_key(&key, Algorithm::Ed25519);
    let signature = key.sign(&content(&TRANSCRIPT), Hash::Sha256);
    assert_eq!(check_certificate_verify(&leaf, ED25519, &TRANSCRIPT, &signature), Ok(()));
    assert_eq!(check_certificate_verify(&leaf, ED25519, &[0; 32], &signature), Err(Refusal::BadSignature));
    assert_eq!(check_certificate_verify(&leaf, ECDSA_P256_SHA256, &TRANSCRIPT, &signature), Err(Refusal::BadSignature));
    assert_eq!(check_certificate_verify(&leaf, ED25519, &TRANSCRIPT, &signature[1..]), Err(Refusal::BadSignature));
}

#[test]
fn p384_and_rsa_root_keys_are_kept_as_leaf_keys() {
    let roots = certificates(ROOTS);
    let p384 = Certificate::read(roots[2]).unwrap();
    assert_eq!(LeafKey::copy(&p384.key).map(|key| key.algorithm()), Ok(Algorithm::EcdsaP384));
    let rsa = Certificate::read(roots[0]).unwrap();
    assert_eq!(LeafKey::copy(&rsa.key).map(|key| key.algorithm()), Ok(Algorithm::Rsa));
    let found = check_certificate_verify(&LeafKey::copy(&p384.key).unwrap(), ECDSA_P384_SHA384, &TRANSCRIPT, &[]);
    assert_eq!(found, Err(Refusal::BadSignature));
}

#[test]
fn the_published_ed25519_vector_holds_through_the_trait() {
    let (key, signature) = (hex(VECTOR_KEY), hex(VECTOR_SIGNATURE));
    let ed25519 = verifier(Algorithm::Ed25519);
    assert_eq!(ed25519.verify(&key, Scheme::Ed25519, b"", &signature), Ok(()));
    assert_eq!(ed25519.verify(&key, Scheme::Ed25519, b"x", &signature), Err(Refusal::BadSignature));
    assert_eq!(ed25519.verify(&key[1..], Scheme::Ed25519, b"", &signature), Err(MALFORMED));
    assert_eq!(ed25519.verify(&key, Scheme::Ecdsa(Hash::Sha256), b"", &signature), Err(Refusal::BadSignature));
}

#[test]
fn p256_signatures_out_of_form_or_range_are_refused() {
    let key = TestKey::p256(3);
    let p256 = verifier(Algorithm::EcdsaP256);
    let message = b"signed";
    let good = key.sign(message, Hash::Sha256);
    assert_eq!(p256.verify(&key.public(), Scheme::Ecdsa(Hash::Sha256), message, &good), Ok(()));
    let one = integer(&[1]);
    let order = integer(&hex(P256_ORDER));
    let wide = [&[0x02, 0x21, 0x01][..], &[0xAA; 32]].concat();
    let padded = vec![0x02, 0x02, 0x00, 0x01];
    for signature in [
        sequence(&[&integer(&[0]), &one]),
        sequence(&[&one, &order]),
        sequence(&[&wide, &one]),
        sequence(&[&padded, &one]),
        sequence(&[&one]),
        sequence(&[&one, &one, &one]),
        [good.as_slice(), &[0]].concat(),
    ] {
        assert_eq!(
            p256.verify(&key.public(), Scheme::Ecdsa(Hash::Sha256), message, &signature),
            Err(Refusal::BadSignature)
        );
    }
    assert_eq!(p256.verify(&key.public()[1..], Scheme::Ecdsa(Hash::Sha256), message, &good), Err(MALFORMED));
    assert_eq!(p256.verify(&[0x04; 65], Scheme::Ecdsa(Hash::Sha256), message, &good), Err(MALFORMED));
}

#[test]
fn schemes_no_implementation_takes_name_other() {
    let other = Err(Unsupported::Algorithm(Algorithm::Other).into());
    for algorithm in [Algorithm::EcdsaP256, Algorithm::EcdsaP384, Algorithm::Rsa, Algorithm::Other] {
        assert_eq!(verifier(algorithm).verify(&[], Scheme::Other, &[], &[]), other, "{algorithm:?}");
    }
    assert_eq!(verifier(Algorithm::Other).verify(&[], Scheme::Ecdsa(Hash::Sha256), &[], &[]), other);
}

#[test]
fn other_signed_contents_do_not_pass_as_a_server_signature() {
    let key = TestKey::p256(3);
    let leaf = leaf_key(&key, Algorithm::EcdsaP256);
    let padding = [b' '; 64];
    let contents: [Vec<u8>; 4] = [
        [&padding[..], b"TLS 1.3, client CertificateVerify\0", &TRANSCRIPT].concat(),
        [&padding[..], b"TLS 1.3, server CertificateVerify", &TRANSCRIPT].concat(),
        [&b"TLS 1.3, server CertificateVerify\0"[..], &TRANSCRIPT].concat(),
        TRANSCRIPT.to_vec(),
    ];
    for content in contents {
        let signature = key.sign(&content, Hash::Sha256);
        assert_eq!(
            check_certificate_verify(&leaf, ECDSA_P256_SHA256, &TRANSCRIPT, &signature),
            Err(Refusal::BadSignature)
        );
    }
}

/// Malleable signatures do no harm: none serves as an identifier.
#[test]
fn a_high_s_p256_signature_is_taken() {
    let key = TestKey::p256(3);
    let message = b"signed";
    let parsed = p256::ecdsa::Signature::from_der(&key.sign(message, Hash::Sha256)).unwrap();
    let (first, second) = parsed.split_scalars();
    let flipped = p256::ecdsa::Signature::from_scalars(first, -*second).unwrap().to_der();
    let p256 = verifier(Algorithm::EcdsaP256);
    assert_eq!(p256.verify(&key.public(), Scheme::Ecdsa(Hash::Sha256), message, flipped.as_bytes()), Ok(()));
}

#[test]
fn ec_keys_must_be_uncompressed_points_on_both_curves() {
    let message = b"signed";
    let curves = [(TestKey::p256(3), Algorithm::EcdsaP256, 32), (TestKey::p384(3), Algorithm::EcdsaP384, 48)];
    for (key, algorithm, length) in curves {
        let (point, signature) = (key.public(), key.sign(message, Hash::Sha256));
        let verify = |bytes: &[u8]| verifier(algorithm).verify(bytes, Scheme::Ecdsa(Hash::Sha256), message, &signature);
        assert_eq!(verify(&point), Ok(()), "{algorithm:?}");
        let (x, y_parity) = (&point[1..=length], point[2 * length] & 1);
        let mut off_curve = point.clone();
        *off_curve.last_mut().unwrap() ^= 1;
        let other_length = if length == 32 { 48 } else { 32 };
        let forms: [(&str, Vec<u8>); 13] = [
            ("compressed", [&[0x02 | y_parity][..], x].concat()),
            ("compressed, other y", [&[0x03 ^ y_parity][..], x].concat()),
            ("compact, x only", [&[0x05][..], x].concat()),
            ("hybrid", [&[0x06 | y_parity][..], &point[1..]].concat()),
            ("hybrid, other y", [&[0x07 ^ y_parity][..], &point[1..]].concat()),
            ("identity", vec![0x00]),
            ("off the curve", off_curve),
            ("no prefix", point[1..].to_vec()),
            ("a byte more", [&point[..], &[0x00]].concat()),
            ("a byte less", point[..point.len() - 1].to_vec()),
            ("coordinates all ones", [&[0x04][..], &vec![0xFF; 2 * length]].concat()),
            ("the other curve's length", [&[0x04][..], &vec![0x01; 2 * other_length]].concat()),
            ("empty", Vec::new()),
        ];
        for (form, bytes) in forms {
            assert_eq!(verify(&bytes), Err(MALFORMED), "{algorithm:?}: {form}");
        }
    }
}

#[test]
fn ed25519_refuses_small_order_keys_and_non_canonical_signatures() {
    let ed25519 = verifier(Algorithm::Ed25519);
    let mut identity = [0; 32];
    identity[0] = 1;
    let mut forged = [0; 64];
    forged[0] = 1;
    for message in [&b""[..], b"any message"] {
        assert_eq!(ed25519.verify(&identity, Scheme::Ed25519, message, &forged), Err(Refusal::BadSignature));
    }
    let key = TestKey::ed25519(3);
    let signature = key.sign(b"signed", Hash::Sha256);
    assert_eq!(ed25519.verify(&key.public(), Scheme::Ed25519, b"signed", &signature), Ok(()));
    let order = hex(ED25519_ORDER);
    let mut carry = 0;
    let mut lifted = signature.clone();
    for (byte, add) in lifted[32..].iter_mut().zip(&order) {
        let sum = u16::from(*byte) + u16::from(*add) + carry;
        *byte = sum as u8;
        carry = sum >> 8;
    }
    assert_eq!(carry, 0);
    assert_eq!(ed25519.verify(&key.public(), Scheme::Ed25519, b"signed", &lifted), Err(Refusal::BadSignature));
}
