//! RSA signatures OpenSSL made with throwaway keys, never stored.

use super::key::PublicKey;
use super::*;

/// Each: key, TLS scheme code, transcript, signature, whether it holds.
const VECTORS: &[u8] = include_bytes!("../fixtures/openssl-rsa.der");
const RSA_PKCS1_SHA256: u16 = 0x0401;
const RSA_PKCS1_SHA384: u16 = 0x0501;
const RSA_PKCS1_SHA512: u16 = 0x0601;
const RSA_PSS_RSAE_SHA256: u16 = 0x0804;
const RSA_PSS_RSAE_SHA384: u16 = 0x0805;
const RSA_PSS_RSAE_SHA512: u16 = 0x0806;
/// The modulus sizes the vectors cover, in bits.
const MODULUS_BITS: [usize; 5] = [2048, 2049, 3072, 4094, 4096];

/// One signature OpenSSL made.
struct Vector {
    key: &'static [u8],
    code: u16,
    transcript: &'static [u8],
    signature: &'static [u8],
    holds: bool,
}

impl Vector {
    fn scheme(&self) -> Scheme {
        match self.code {
            RSA_PKCS1_SHA256 => Scheme::RsaPkcs1(Hash::Sha256),
            RSA_PKCS1_SHA384 => Scheme::RsaPkcs1(Hash::Sha384),
            RSA_PKCS1_SHA512 => Scheme::RsaPkcs1(Hash::Sha512),
            RSA_PSS_RSAE_SHA256 => Scheme::RsaPss(Hash::Sha256),
            RSA_PSS_RSAE_SHA384 => Scheme::RsaPss(Hash::Sha384),
            RSA_PSS_RSAE_SHA512 => Scheme::RsaPss(Hash::Sha512),
            _ => panic!("unknown code {:04x}", self.code),
        }
    }

    fn is_pss(&self) -> bool {
        matches!(self.scheme(), Scheme::RsaPss(_))
    }

    /// The RSAPublicKey inside the vector's SubjectPublicKeyInfo.
    fn public(&self) -> PublicKey<'static> {
        let key = PublicKey::read(self.key).unwrap();
        assert_eq!(key.algorithm, Algorithm::Rsa);
        key
    }

    fn verify(&self, scheme: Scheme, transcript: &[u8], signature: &[u8]) -> Result<(), Refusal> {
        verifier(Algorithm::Rsa).verify(self.public().bytes, scheme, &content(transcript), signature)
    }
}

fn vectors() -> Vec<Vector> {
    let all = cursor::only(VECTORS, 0x30).unwrap().value;
    let read = |element: Result<cursor::Element<'static>, Refusal>| {
        let mut fields = Cursor::new(element.unwrap().value).unwrap();
        let mut next = || fields.next().unwrap().unwrap();
        let key = next().whole;
        let code = next().value.iter().fold(0, |code, byte| code << 8 | u16::from(*byte));
        let (transcript, signature, holds) = (next().value, next().value, next().value == [0xFF]);
        Vector { key, code, transcript, signature, holds }
    };
    Cursor::new(all).unwrap().map(read).collect()
}

fn bits(vector: &Vector) -> usize {
    let mut fields = Cursor::new(cursor::only(vector.public().bytes, 0x30).unwrap().value).unwrap();
    let modulus = fields.next().unwrap().unwrap().value;
    let modulus = modulus.strip_prefix(&[0]).unwrap_or(modulus);
    modulus.len() * 8 - modulus[0].leading_zeros() as usize
}

#[test]
fn openssl_signatures_pass_and_its_other_salts_refuse() {
    let vectors = vectors();
    assert_eq!(vectors.len(), 22);
    for vector in &vectors {
        let found = vector.verify(vector.scheme(), vector.transcript, vector.signature);
        let expected = if vector.holds { Ok(()) } else { Err(Refusal::BadSignature) };
        assert_eq!(found, expected, "{} bits, {:04x}", bits(vector), vector.code);
    }
    let sizes: Vec<usize> = vectors.iter().map(bits).collect();
    assert!(MODULUS_BITS.iter().all(|size| sizes.contains(size)));
    assert_eq!(vectors.iter().filter(|vector| !vector.holds).count(), 3);
}

#[test]
fn exponents_three_and_the_largest_taken_verify() {
    let exponent = |vector: &Vector| {
        let mut fields = Cursor::new(cursor::only(vector.public().bytes, 0x30).unwrap().value).unwrap();
        fields.nth(1).unwrap().unwrap().value.to_vec()
    };
    let vectors = vectors();
    for wanted in [&[0x03][..], &[0x01, 0xFF, 0xFF], &[0x01, 0x00, 0x01]] {
        let with = vectors.iter().filter(|vector| exponent(vector) == wanted).collect::<Vec<_>>();
        assert!(with.iter().any(|vector| vector.is_pss()) && with.iter().any(|vector| !vector.is_pss()));
        for vector in with.into_iter().filter(|vector| vector.holds) {
            assert_eq!(vector.verify(vector.scheme(), vector.transcript, vector.signature), Ok(()));
        }
    }
}

#[test]
fn pss_signatures_pass_as_certificate_verify_once() {
    for vector in vectors().iter().filter(|vector| vector.is_pss()) {
        let leaf = LeafKey::copy(&vector.public()).unwrap();
        let found = check_certificate_verify(&leaf, vector.code, vector.transcript, vector.signature);
        assert_eq!(found, if vector.holds { Ok(()) } else { Err(Refusal::BadSignature) });
        let other = [0x5A; 32];
        let moved = check_certificate_verify(&leaf, vector.code, &other, vector.signature);
        assert_eq!(moved, Err(Refusal::BadSignature));
        let pkcs1 = check_certificate_verify(&leaf, RSA_PKCS1_SHA256, vector.transcript, vector.signature);
        assert_eq!(pkcs1, Err(Unsupported::Algorithm(Algorithm::Other).into()));
        for code in [0x0403, 0x0503, 0x0807] {
            let found = check_certificate_verify(&leaf, code, vector.transcript, vector.signature);
            assert_eq!(found, Err(Refusal::BadSignature), "{code:04x}");
        }
    }
}

#[test]
fn a_flipped_bit_in_any_openssl_signature_refuses() {
    for vector in vectors().iter().filter(|vector| vector.holds) {
        let length = vector.signature.len();
        for at in [0, 1, length / 3, length / 2, length - 2, length - 1] {
            for bit in [0x01, 0x10, 0x80] {
                let mut flipped = vector.signature.to_vec();
                flipped[at] ^= bit;
                let found = vector.verify(vector.scheme(), vector.transcript, &flipped);
                assert_eq!(found, Err(Refusal::BadSignature), "{:04x} {at} {bit}", vector.code);
            }
        }
        let mut transcript = vector.transcript.to_vec();
        transcript[0] ^= 1;
        assert_eq!(vector.verify(vector.scheme(), &transcript, vector.signature), Err(Refusal::BadSignature));
    }
}

#[test]
fn padding_and_hash_must_be_the_schemes() {
    let hashes = [Hash::Sha256, Hash::Sha384, Hash::Sha512];
    for vector in vectors().iter().filter(|vector| vector.holds) {
        let schemes = hashes.iter().flat_map(|hash| [Scheme::RsaPkcs1(*hash), Scheme::RsaPss(*hash)]);
        for scheme in schemes.filter(|scheme| *scheme != vector.scheme()) {
            let found = vector.verify(scheme, vector.transcript, vector.signature);
            assert_eq!(found, Err(Refusal::BadSignature), "{:04x} as {scheme:?}", vector.code);
        }
        let other_kinds = [Scheme::Ecdsa(Hash::Sha256), Scheme::Ed25519];
        for scheme in other_kinds {
            assert_eq!(vector.verify(scheme, vector.transcript, vector.signature), Err(Refusal::BadSignature));
        }
        for scheme in [Scheme::Sha1, Scheme::Md5, Scheme::RsaPssCertificate] {
            let found = vector.verify(scheme, vector.transcript, vector.signature);
            assert_eq!(found, Err(Unsupported::Scheme(scheme).into()));
        }
    }
}

/// When modulus bits minus one fill whole bytes.
#[test]
fn a_pss_encoding_one_byte_shorter_than_the_modulus_holds() {
    let vectors = vectors();
    let short = vectors.iter().find(|vector| bits(vector) == 2049 && vector.is_pss()).unwrap();
    assert_eq!(short.signature.len(), 257);
    assert_eq!(short.verify(short.scheme(), short.transcript, short.signature), Ok(()));
}
