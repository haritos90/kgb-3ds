//! Certificates made in the test, from seeds or listed primes.

use std::time::Duration;

use der::Encode;
use der::asn1::{GeneralizedTime, UtcTime};
use ed25519_compact::{KeyPair, Seed};
use p256::ecdsa::signature::hazmat::PrehashSigner;
use p256::ecdsa::{Signature, SigningKey};
use sha2::{Digest, Sha256, Sha384, Sha512};

use super::prime::{PrimeKey, RSA_KEY, rsa_algorithm};
use super::{CAPTURED, Hash};

const EC_PUBLIC_KEY: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
const P256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2B, 0x81, 0x04, 0x00, 0x22];
const ED25519: &[u8] = &[0x2B, 0x65, 0x70];
const ECDSA_SHA256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02];
const ECDSA_SHA384: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x03];
const ECDSA_SHA512: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x04];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1D, 0x13];
const KEY_USAGE: &[u8] = &[0x55, 0x1D, 0x0F];
const EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1D, 0x25];
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1D, 0x11];
pub const SERVER_AUTH: &[u8] = &[0x2B, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
pub const CLIENT_AUTH: &[u8] = &[0x2B, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x02];
/// Key usage bits in the first byte.
pub const DIGITAL_SIGNATURE: u8 = 0x80;
pub const KEY_ENCIPHERMENT: u8 = 0x20;
pub const KEY_CERT_SIGN: u8 = 0x04;
pub const CRL_SIGN: u8 = 0x02;
/// The first year UTCTime cannot write.
const GENERALIZED_FROM: u64 = 2_524_608_000;
/// Made certificates stay valid this long past the capture.
pub const YEAR_SECONDS: u64 = 365 * 86_400;

/// Keys from seeds or listed primes, held in test memory.
pub enum TestKey {
    P256(SigningKey),
    P384(p384::ecdsa::SigningKey),
    Ed25519(KeyPair),
    Rsa(PrimeKey),
}

impl TestKey {
    pub fn p256(seed: u8) -> TestKey {
        TestKey::P256(SigningKey::from_slice(&[seed; 32]).unwrap())
    }

    pub fn p384(seed: u8) -> TestKey {
        TestKey::P384(p384::ecdsa::SigningKey::from_slice(&[seed; 48]).unwrap())
    }

    pub fn ed25519(seed: u8) -> TestKey {
        TestKey::Ed25519(KeyPair::from_seed(Seed::new([seed; Seed::BYTES])))
    }

    pub fn rsa(bits: usize, exponent: u32) -> TestKey {
        TestKey::Rsa(PrimeKey::new(bits, exponent))
    }

    /// The bytes a SubjectPublicKeyInfo's BIT STRING holds.
    pub fn public(&self) -> Vec<u8> {
        match self {
            TestKey::P256(key) => key.verifying_key().to_encoded_point(false).as_bytes().to_vec(),
            TestKey::P384(key) => key.verifying_key().to_encoded_point(false).as_bytes().to_vec(),
            TestKey::Ed25519(pair) => pair.pk.to_vec(),
            TestKey::Rsa(key) => key.public(),
        }
    }

    pub fn key_info(&self) -> Vec<u8> {
        let identifier = match self {
            TestKey::P256(_) => sequence(&[&oid(EC_PUBLIC_KEY), &oid(P256)]),
            TestKey::P384(_) => sequence(&[&oid(EC_PUBLIC_KEY), &oid(P384)]),
            TestKey::Ed25519(_) => sequence(&[&oid(ED25519)]),
            TestKey::Rsa(_) => sequence(&[RSA_KEY]),
        };
        sequence(&[&identifier, &bit_string(&self.public())])
    }

    /// The AlgorithmIdentifier of its signatures over `hash`.
    pub fn algorithm(&self, hash: Hash) -> Vec<u8> {
        match (self, hash) {
            (TestKey::Ed25519(_), _) => sequence(&[&oid(ED25519)]),
            (TestKey::P256(_) | TestKey::P384(_), Hash::Sha256) => sequence(&[&oid(ECDSA_SHA256)]),
            (TestKey::P256(_) | TestKey::P384(_), Hash::Sha384) => sequence(&[&oid(ECDSA_SHA384)]),
            (TestKey::P256(_) | TestKey::P384(_), Hash::Sha512) => sequence(&[&oid(ECDSA_SHA512)]),
            (TestKey::Rsa(_), hash) => rsa_algorithm(hash),
        }
    }

    /// Its signature over `message`: DER for ECDSA, raw otherwise.
    pub fn sign(&self, message: &[u8], hash: Hash) -> Vec<u8> {
        let prehash = match hash {
            Hash::Sha256 => Sha256::digest(message).to_vec(),
            Hash::Sha384 => Sha384::digest(message).to_vec(),
            Hash::Sha512 => Sha512::digest(message).to_vec(),
        };
        let (first, second) = match self {
            TestKey::P256(key) => {
                let signature: Signature = key.sign_prehash(&prehash).unwrap();
                let (first, second) = signature.split_bytes();
                (first.to_vec(), second.to_vec())
            }
            TestKey::P384(key) => {
                let signature: p384::ecdsa::Signature = key.sign_prehash(&prehash).unwrap();
                let (first, second) = signature.split_bytes();
                (first.to_vec(), second.to_vec())
            }
            TestKey::Ed25519(pair) => return pair.sk.sign(message, None).to_vec(),
            TestKey::Rsa(key) => return key.sign(message, hash),
        };
        sequence(&[&integer(&first), &integer(&second)])
    }
}

/// What a made certificate says.
pub struct Spec<'k> {
    pub subject: &'static str,
    pub issuer: &'static str,
    pub key: &'k TestKey,
    pub not_before: u64,
    pub not_after: u64,
    pub hash: Hash,
    pub extensions: Vec<Vec<u8>>,
    /// A SubjectPublicKeyInfo to carry in place of `key`'s.
    pub key_info: Option<Vec<u8>>,
}

impl<'k> Spec<'k> {
    /// A server's certificate for `name`, as public authorities issue them.
    pub fn leaf(name: &'static str, issuer: &'static str, key: &'k TestKey) -> Spec<'k> {
        let extensions = vec![
            basic_constraints(false, None),
            key_usage(DIGITAL_SIGNATURE),
            purposes(&[SERVER_AUTH]),
            names(&[name]),
        ];
        Spec {
            subject: name,
            issuer,
            key,
            not_before: CAPTURED - YEAR_SECONDS,
            not_after: CAPTURED + YEAR_SECONDS,
            hash: Hash::Sha256,
            extensions,
            key_info: None,
        }
    }

    /// An authority's certificate, with no path length.
    pub fn authority(subject: &'static str, issuer: &'static str, key: &'k TestKey) -> Spec<'k> {
        let extensions = vec![basic_constraints(true, None), key_usage(DIGITAL_SIGNATURE | KEY_CERT_SIGN | CRL_SIGN)];
        Spec {
            subject,
            issuer,
            key,
            not_before: CAPTURED - YEAR_SECONDS,
            not_after: CAPTURED + YEAR_SECONDS,
            hash: Hash::Sha256,
            extensions,
            key_info: None,
        }
    }

    pub fn with(mut self, extension: Vec<u8>) -> Spec<'k> {
        self.extensions.push(extension);
        self
    }

    /// Its extensions, with those `id` names left out.
    pub fn without(mut self, id: &[u8]) -> Spec<'k> {
        let encoded = oid(id);
        self.extensions.retain(|extension| !extension.windows(encoded.len()).any(|part| part == encoded));
        self
    }

    /// The signed part, as a v3 certificate carries it.
    pub fn signed(&self, signer: &TestKey) -> Vec<u8> {
        let version = tlv(0xA0, &integer(&[2]));
        let validity = sequence(&[&time(self.not_before), &time(self.not_after)]);
        let extensions = tlv(0xA3, &sequence(&self.extensions.iter().map(Vec::as_slice).collect::<Vec<_>>()));
        let key_info = self.key_info.clone().unwrap_or_else(|| self.key.key_info());
        let fields: [&[u8]; 8] = [
            &version,
            &integer(&[1]),
            &signer.algorithm(self.hash),
            &name(self.issuer),
            &validity,
            &name(self.subject),
            &key_info,
            &extensions,
        ];
        sequence(&fields)
    }

    /// The whole certificate, signed by `signer`.
    pub fn signed_by(&self, signer: &TestKey) -> Vec<u8> {
        seal(&self.signed(signer), signer, self.hash)
    }
}

/// The certificate of `signed`, signed by `signer` over `hash`.
pub fn seal(signed: &[u8], signer: &TestKey, hash: Hash) -> Vec<u8> {
    sequence(&[signed, &signer.algorithm(hash), &bit_string(&signer.sign(signed, hash))])
}

pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len();
    let header = match length {
        0..=0x7F => vec![tag, length as u8],
        0x80..=0xFF => vec![tag, 0x81, length as u8],
        _ => vec![tag, 0x82, (length >> 8) as u8, length as u8],
    };
    [header.as_slice(), content].concat()
}

pub fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

pub fn oid(content: &[u8]) -> Vec<u8> {
    tlv(0x06, content)
}

pub fn bit_string(bytes: &[u8]) -> Vec<u8> {
    tlv(0x03, &[&[0], bytes].concat())
}

/// A non-negative INTEGER of the big-endian `magnitude`.
pub fn integer(magnitude: &[u8]) -> Vec<u8> {
    let digits = match magnitude.iter().position(|byte| *byte != 0) {
        Some(first) => &magnitude[first..],
        None => &[0],
    };
    let sign = if digits[0] & 0x80 == 0 { &[][..] } else { &[0] };
    tlv(0x02, &[sign, digits].concat())
}

/// A Name holding one common name.
pub fn name(common: &str) -> Vec<u8> {
    let part = sequence(&[&oid(COMMON_NAME), &tlv(0x0C, common.as_bytes())]);
    sequence(&[&tlv(0x31, &part)])
}

/// A validity time, UTCTime or GeneralizedTime as the year asks.
fn time(seconds: u64) -> Vec<u8> {
    let since = Duration::from_secs(seconds);
    let mut buffer = [0; 32];
    if seconds < GENERALIZED_FROM {
        UtcTime::from_unix_duration(since).unwrap().encode_to_slice(&mut buffer).unwrap().to_vec()
    } else {
        GeneralizedTime::from_unix_duration(since).unwrap().encode_to_slice(&mut buffer).unwrap().to_vec()
    }
}

pub fn extension(id: &[u8], is_critical: bool, value: &[u8]) -> Vec<u8> {
    let critical = if is_critical { vec![0x01, 0x01, 0xFF] } else { Vec::new() };
    sequence(&[&oid(id), &critical, &tlv(0x04, value)])
}

pub fn basic_constraints(is_authority: bool, path_length: Option<u8>) -> Vec<u8> {
    let flag = if is_authority { vec![0x01, 0x01, 0xFF] } else { Vec::new() };
    let length = path_length.map_or_default(|most| integer(&[most]));
    extension(BASIC_CONSTRAINTS, true, &sequence(&[&flag, &length]))
}

/// Key usage of the first eight bits, none left unused.
pub fn key_usage(bits: u8) -> Vec<u8> {
    extension(KEY_USAGE, true, &tlv(0x03, &[0, bits]))
}

pub fn purposes(ids: &[&[u8]]) -> Vec<u8> {
    let listed: Vec<Vec<u8>> = ids.iter().map(|id| oid(id)).collect();
    extension(EXTENDED_KEY_USAGE, false, &sequence(&listed.iter().map(Vec::as_slice).collect::<Vec<_>>()))
}

pub fn names(hosts: &[&str]) -> Vec<u8> {
    let listed: Vec<Vec<u8>> = hosts.iter().map(|host| tlv(0x82, host.as_bytes())).collect();
    extension(SUBJECT_ALT_NAME, false, &sequence(&listed.iter().map(Vec::as_slice).collect::<Vec<_>>()))
}
