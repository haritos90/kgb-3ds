//! Which key, scheme and code pass together, or what refuses.

use super::build::TestKey;
use super::key::PublicKey;
use super::prime::PrimeKey;
use super::*;

const TRANSCRIPT: [u8; 48] = [0x42; 48];
/// ECDSA signatures OpenSSL made, after the message they sign.
const OPENSSL_EC: &str = include_str!("../fixtures/openssl-ec.txt");
/// RSASSA-PSS signatures OpenSSL made over a 32-byte transcript.
const OPENSSL_PSS: &str = include_str!("../fixtures/openssl-pss.txt");
/// The codes the checker maps to a check.
const MAPPED: [u16; 6] = [0x0403, 0x0503, 0x0807, 0x0804, 0x0805, 0x0806];
/// Each scheme a certificate can name.
const NAMED_SCHEMES: [Scheme; 11] = [
    Scheme::Ecdsa(Hash::Sha256),
    Scheme::Ecdsa(Hash::Sha384),
    Scheme::Ecdsa(Hash::Sha512),
    Scheme::Ed25519,
    Scheme::RsaPkcs1(Hash::Sha256),
    Scheme::RsaPkcs1(Hash::Sha384),
    Scheme::RsaPkcs1(Hash::Sha512),
    Scheme::RsaPssCertificate,
    Scheme::Sha1,
    Scheme::Md5,
    Scheme::Other,
];

fn leaf(algorithm: Algorithm, bytes: &[u8]) -> LeafKey {
    LeafKey::copy(&PublicKey { algorithm, bytes }).unwrap()
}

fn hash_named(name: &str) -> Hash {
    match name {
        "sha256" => Hash::Sha256,
        "sha384" => Hash::Sha384,
        "sha512" => Hash::Sha512,
        _ => panic!("no hash {name}"),
    }
}

fn pss_code(hash: Hash) -> u16 {
    match hash {
        Hash::Sha256 => 0x0804,
        Hash::Sha384 => 0x0805,
        Hash::Sha512 => 0x0806,
    }
}

/// Each signature made here passes under its one code only.
#[test]
fn every_handshake_code_takes_one_kind_of_signature_or_none() {
    let (p256, p384, ed25519) = (TestKey::p256(21), TestKey::p384(22), TestKey::ed25519(23));
    let rsa = PrimeKey::new(2048, 65_537);
    let keys = [
        leaf(Algorithm::EcdsaP256, &p256.public()),
        leaf(Algorithm::EcdsaP384, &p384.public()),
        leaf(Algorithm::Ed25519, &ed25519.public()),
        leaf(Algorithm::Rsa, &rsa.public()),
    ];
    for transcript in [&TRANSCRIPT[..32], &TRANSCRIPT[..]] {
        let content = content(transcript);
        let mut made: Vec<(usize, Vec<u8>, Option<u16>)> = vec![
            (0, p256.sign(&content, Hash::Sha256), Some(0x0403)),
            (1, p384.sign(&content, Hash::Sha384), Some(0x0503)),
            (2, ed25519.sign(&content, Hash::Sha256), Some(0x0807)),
        ];
        for hash in HASHES {
            made.push((3, pss::signed(&rsa, hash, &content), Some(pss_code(hash))));
            made.push((3, rsa.sign(&content, hash), None));
        }
        made.extend([(0, p256.sign(&content, Hash::Sha384), None), (0, p256.sign(&content, Hash::Sha512), None)]);
        made.extend([(1, p384.sign(&content, Hash::Sha256), None), (1, p384.sign(&content, Hash::Sha512), None)]);
        for (at, (signer, signature, code_for)) in made.iter().enumerate() {
            for code in 0..=u16::MAX {
                let expected = match code {
                    _ if Some(code) == *code_for => Ok(()),
                    _ if MAPPED.contains(&code) => Err(Refusal::BadSignature),
                    _ => Err(Unsupported::Algorithm(Algorithm::Other).into()),
                };
                let found = check_certificate_verify(&keys[*signer], code, transcript, signature);
                assert_eq!(found, expected, "signature {at} under {code:04x}");
            }
            for (other, key) in keys.iter().enumerate().filter(|(other, _)| other != signer) {
                for code in MAPPED {
                    let found = check_certificate_verify(key, code, transcript, signature);
                    assert_eq!(found, Err(Refusal::BadSignature), "signature {at} by key {other} under {code:04x}");
                }
            }
        }
    }
}

/// What an `algorithm` key answers for `scheme`, signed by it.
fn answer(algorithm: Algorithm, scheme: Scheme) -> Result<(), Refusal> {
    let is_ecdsa = matches!(algorithm, Algorithm::EcdsaP256 | Algorithm::EcdsaP384);
    match (algorithm, scheme) {
        (Algorithm::Other, _) | (_, Scheme::Other) => Err(Unsupported::Algorithm(Algorithm::Other).into()),
        (_, Scheme::Sha1 | Scheme::Md5) | (Algorithm::Rsa, Scheme::RsaPssCertificate) => {
            Err(Unsupported::Scheme(scheme).into())
        }
        (_, Scheme::Ecdsa(Hash::Sha256 | Hash::Sha384)) if is_ecdsa => Ok(()),
        (Algorithm::Rsa, Scheme::RsaPkcs1(_)) | (Algorithm::Ed25519, Scheme::Ed25519) => Ok(()),
        (_, Scheme::Ecdsa(Hash::Sha512)) if is_ecdsa => Err(Unsupported::Scheme(scheme).into()),
        _ => Err(Refusal::BadSignature),
    }
}

/// Each kind of key against each scheme a certificate names.
#[test]
fn certificate_schemes_pass_only_with_their_own_kind_of_key() {
    let message = b"the signed part of a certificate";
    let keys = [
        (Algorithm::EcdsaP256, TestKey::p256(31)),
        (Algorithm::EcdsaP384, TestKey::p384(32)),
        (Algorithm::Ed25519, TestKey::ed25519(33)),
        (Algorithm::Rsa, TestKey::rsa(2048, 65_537)),
    ];
    for (algorithm, key) in &keys {
        for scheme in NAMED_SCHEMES {
            let hash = match scheme {
                Scheme::Ecdsa(hash) | Scheme::RsaPkcs1(hash) | Scheme::RsaPss(hash) => hash,
                _ => Hash::Sha256,
            };
            let found = verifier(*algorithm).verify(&key.public(), scheme, message, &key.sign(message, hash));
            assert_eq!(found, answer(*algorithm, scheme), "{algorithm:?} key, {scheme:?}");
        }
    }
    for scheme in NAMED_SCHEMES {
        let found = verifier(Algorithm::Other).verify(&[0x04; 133], scheme, message, &[0x30, 0x00]);
        assert_eq!(found, answer(Algorithm::Other, scheme), "{scheme:?}");
    }
}

/// OpenSSL's ECDSA, with hashes shorter and longer than the curve.
#[test]
fn openssl_ecdsa_signatures_pass_with_each_hash_on_each_curve() {
    let mut lines = fixture_lines(OPENSSL_EC);
    let message = hex(lines.next().unwrap());
    for line in lines {
        let [curve, hash, key_info, signature] = line.split(' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let (hash, key_info, signature) = (hash_named(hash), hex(key_info), hex(signature));
        let key = PublicKey::read(&key_info).unwrap();
        let named = if curve == "P-256" { Algorithm::EcdsaP256 } else { Algorithm::EcdsaP384 };
        assert_eq!(key.algorithm, named, "{curve}");
        let verify = |hash| verifier(key.algorithm).verify(key.bytes, Scheme::Ecdsa(hash), &message, &signature);
        let expected = if hash == Hash::Sha512 { Err(Unsupported::Scheme(Scheme::Ecdsa(hash)).into()) } else { Ok(()) };
        assert_eq!(verify(hash), expected, "{curve} {hash:?}");
        let other = if hash == Hash::Sha256 { Hash::Sha384 } else { Hash::Sha256 };
        assert_eq!(verify(other), Err(Refusal::BadSignature), "{curve} {hash:?} as {other:?}");
    }
}

/// Bits of the modulus in an RSAPublicKey.
fn modulus_bits(key: &[u8]) -> usize {
    let fields = cursor::only(key, 0x30).unwrap().value;
    let modulus = Cursor::new(fields).unwrap().next().unwrap().unwrap().value;
    let modulus = modulus.strip_prefix(&[0]).unwrap_or(modulus);
    modulus.len() * 8 - modulus[0].leading_zeros() as usize
}

/// OpenSSL's PSS, at lengths past a byte and odd exponents.
#[test]
fn openssl_pss_signatures_pass_as_certificate_verify() {
    let mut bits_past_a_byte = Vec::new();
    for line in fixture_lines(OPENSSL_PSS) {
        let [hash, exponent, key_info, signature] = line.split(' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let (code, key_info, signature) = (pss_code(hash_named(hash)), hex(key_info), hex(signature));
        let key = PublicKey::read(&key_info).unwrap();
        let leaf = LeafKey::copy(&key).unwrap();
        let found = check_certificate_verify(&leaf, code, &TRANSCRIPT[..32], &signature);
        assert_eq!(found, Ok(()), "{hash}, e {exponent}");
        if let Some(shorter) = signature.strip_prefix(&[0]) {
            let found = check_certificate_verify(&leaf, code, &TRANSCRIPT[..32], shorter);
            assert_eq!(found, Err(Refusal::BadSignature), "{hash}, e {exponent}, a byte shorter");
        }
        bits_past_a_byte.push(modulus_bits(key.bytes) % 8);
    }
    assert!(bits_past_a_byte.contains(&1), "{bits_past_a_byte:?}");
}
