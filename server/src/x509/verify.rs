//! Signature checks behind one trait, one implementation per algorithm.

use der::Decode;
use der::asn1::UintRef;
use p256::ecdsa::signature::hazmat::PrehashVerifier;

use super::cursor::{self, Cursor, INTEGER, SEQUENCE};
use super::digest::Hashed;
use super::key::{Algorithm, Hash, Scheme};
use super::refusal::{MALFORMED, Refusal, Unsupported};
use super::rsa;
use crate::signature::Key;

/// Bytes of a scalar, or a coordinate, on each curve.
const P256_SCALAR_BYTES: usize = 32;
const P384_SCALAR_BYTES: usize = 48;
/// SEC 1's mark for a point given by both coordinates.
const UNCOMPRESSED: u8 = 0x04;

/// Checks the signatures of one algorithm's keys.
pub trait Verify {
    /// Whether `key` made `signature` over `message` as `scheme` says.
    fn verify(&self, key: &[u8], scheme: Scheme, message: &[u8], signature: &[u8]) -> Result<(), Refusal>;
}

/// ECDSA over P-256, with SHA-256 or SHA-384.
pub struct EcdsaP256;
/// ECDSA over P-384, with SHA-384 or SHA-256.
pub struct EcdsaP384;
/// Ed25519, on the same code as the release signature.
pub struct Ed25519;
/// RSA of 2,048 to 4,096 bits: PKCS1-v1_5 or PSS.
pub struct Rsa;
/// Every other algorithm, which refuses as not supported.
pub struct Unknown;

/// The implementation that checks `algorithm`'s signatures.
#[optimize(size)]
pub fn verifier(algorithm: Algorithm) -> &'static dyn Verify {
    match algorithm {
        Algorithm::EcdsaP256 => &EcdsaP256,
        Algorithm::EcdsaP384 => &EcdsaP384,
        Algorithm::Ed25519 => &Ed25519,
        Algorithm::Rsa => &Rsa,
        Algorithm::Other => &Unknown,
    }
}

#[optimize(size)]
fn unsupported(algorithm: Algorithm) -> Refusal {
    Refusal::Unsupported(Unsupported::Algorithm(algorithm))
}

impl Verify for EcdsaP256 {
    #[optimize(size)]
    fn verify(&self, key: &[u8], scheme: Scheme, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
        let prehash = ecdsa_prehash(scheme, message)?;
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(uncompressed::<P256_SCALAR_BYTES>(key)?)
            .map_err(|_| MALFORMED)?;
        let mut both = [0; 2 * P256_SCALAR_BYTES];
        let signature = scalars::<P256_SCALAR_BYTES>(signature, &mut both)
            .and_then(|both| p256::ecdsa::Signature::from_slice(both).ok())
            .ok_or(Refusal::BadSignature)?;
        key.verify_prehash(prehash.as_bytes(), &signature).map_err(|_| Refusal::BadSignature)
    }
}

impl Verify for EcdsaP384 {
    #[optimize(size)]
    fn verify(&self, key: &[u8], scheme: Scheme, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
        let prehash = ecdsa_prehash(scheme, message)?;
        let key = p384::ecdsa::VerifyingKey::from_sec1_bytes(uncompressed::<P384_SCALAR_BYTES>(key)?)
            .map_err(|_| MALFORMED)?;
        let mut both = [0; 2 * P384_SCALAR_BYTES];
        let signature = scalars::<P384_SCALAR_BYTES>(signature, &mut both)
            .and_then(|both| p384::ecdsa::Signature::from_slice(both).ok())
            .ok_or(Refusal::BadSignature)?;
        key.verify_prehash(prehash.as_bytes(), &signature).map_err(|_| Refusal::BadSignature)
    }
}

/// `key`, if only the mark and two `BYTES`-long coordinates.
#[optimize(size)]
fn uncompressed<const BYTES: usize>(key: &[u8]) -> Result<&[u8], Refusal> {
    match key {
        [UNCOMPRESSED, coordinates @ ..] if coordinates.len() == 2 * BYTES => Ok(key),
        _ => Err(MALFORMED),
    }
}

/// The hash an ECDSA signature as `scheme` is made over.
#[optimize(size)]
fn ecdsa_prehash(scheme: Scheme, message: &[u8]) -> Result<Hashed, Refusal> {
    match scheme {
        // RFC 5758 ties no hash to a curve; handshakes do.
        Scheme::Ecdsa(hash @ (Hash::Sha256 | Hash::Sha384)) => Ok(Hashed::of(hash, &[message])),
        Scheme::Ecdsa(Hash::Sha512) | Scheme::Sha1 | Scheme::Md5 => Err(Unsupported::Scheme(scheme).into()),
        Scheme::Other => Err(unsupported(Algorithm::Other)),
        Scheme::Ed25519 | Scheme::RsaPkcs1(_) | Scheme::RsaPss(_) | Scheme::RsaPssCertificate => {
            Err(Refusal::BadSignature)
        }
    }
}

/// An ECDSA-Sig-Value's two scalars into `both`, each `BYTES` long.
#[optimize(size)]
fn scalars<'b, const BYTES: usize>(der: &[u8], both: &'b mut [u8]) -> Option<&'b [u8]> {
    let mut scalars = Cursor::new(cursor::only(der, SEQUENCE).ok()?.value).ok()?;
    let (halves, rest) = both.as_chunks_mut::<BYTES>();
    if halves.len() != 2 || !rest.is_empty() {
        return None;
    }
    for half in halves {
        let digits = UintRef::from_der(scalars.read(INTEGER).ok()?.whole).ok()?.as_bytes();
        let start = half.len().checked_sub(digits.len())?;
        half.get_mut(start..)?.copy_from_slice(digits);
    }
    scalars.finish().ok()?;
    Some(both)
}

impl Verify for Ed25519 {
    #[optimize(size)]
    fn verify(&self, key: &[u8], scheme: Scheme, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
        match scheme {
            Scheme::Ed25519 => {}
            Scheme::Sha1 | Scheme::Md5 => return Err(Unsupported::Scheme(scheme).into()),
            Scheme::Other => return Err(unsupported(Algorithm::Other)),
            Scheme::Ecdsa(_) | Scheme::RsaPkcs1(_) | Scheme::RsaPss(_) | Scheme::RsaPssCertificate => {
                return Err(Refusal::BadSignature);
            }
        }
        let key = Key(key.try_into().map_err(|_| MALFORMED)?);
        if key.has_signed(message, signature) { Ok(()) } else { Err(Refusal::BadSignature) }
    }
}

impl Verify for Rsa {
    #[optimize(size)]
    fn verify(&self, key: &[u8], scheme: Scheme, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
        rsa::verify(key, scheme, message, signature)
    }
}

impl Verify for Unknown {
    #[optimize(size)]
    fn verify(&self, _: &[u8], _: Scheme, _: &[u8], _: &[u8]) -> Result<(), Refusal> {
        Err(unsupported(Algorithm::Other))
    }
}
