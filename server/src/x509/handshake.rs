//! The server's handshake signature, CertificateVerify, by its leaf key.

use super::LeafKey;
use super::key::{Algorithm, Hash, Scheme};
use super::refusal::{MALFORMED, Refusal, Unsupported};
use super::verify::verifier;

/// SignatureScheme codes of TLS 1.3 servers' signatures.
const ECDSA_P256_SHA256: u16 = 0x0403;
const ECDSA_P384_SHA384: u16 = 0x0503;
const ED25519: u16 = 0x0807;
const RSA_PSS_RSAE_SHA256: u16 = 0x0804;
const RSA_PSS_RSAE_SHA384: u16 = 0x0805;
const RSA_PSS_RSAE_SHA512: u16 = 0x0806;
/// The signed content: spaces, the server's context, the transcript hash.
const PADDING_BYTES: usize = 64;
const PADDING: u8 = b' ';
const SERVER_CONTEXT: &[u8] = b"TLS 1.3, server CertificateVerify\0";
/// Transcript hashes of the SHA-256 and SHA-384 suites.
const TRANSCRIPT_HASH_BYTES: [usize; 2] = [32, 48];
const CONTENT_BYTES_MAX: usize = PADDING_BYTES + SERVER_CONTEXT.len() + 48;

/// Checks CertificateVerify: `signature`, made as `scheme`, over the transcript.
#[optimize(size)]
pub fn check_certificate_verify(
    key: &LeafKey,
    scheme: u16,
    transcript_hash: &[u8],
    signature: &[u8],
) -> Result<(), Refusal> {
    let (algorithm, scheme) = match scheme {
        ECDSA_P256_SHA256 => (Algorithm::EcdsaP256, Scheme::Ecdsa(Hash::Sha256)),
        ECDSA_P384_SHA384 => (Algorithm::EcdsaP384, Scheme::Ecdsa(Hash::Sha384)),
        ED25519 => (Algorithm::Ed25519, Scheme::Ed25519),
        RSA_PSS_RSAE_SHA256 => (Algorithm::Rsa, Scheme::RsaPss(Hash::Sha256)),
        RSA_PSS_RSAE_SHA384 => (Algorithm::Rsa, Scheme::RsaPss(Hash::Sha384)),
        RSA_PSS_RSAE_SHA512 => (Algorithm::Rsa, Scheme::RsaPss(Hash::Sha512)),
        _ => return Err(Unsupported::Algorithm(Algorithm::Other).into()),
    };
    if algorithm != key.algorithm() {
        return Err(Refusal::BadSignature);
    }
    if !TRANSCRIPT_HASH_BYTES.contains(&transcript_hash.len()) {
        return Err(MALFORMED);
    }
    let mut content = [PADDING; CONTENT_BYTES_MAX];
    let hash_at = PADDING_BYTES + SERVER_CONTEXT.len();
    let end = hash_at + transcript_hash.len();
    content.get_mut(PADDING_BYTES..hash_at).ok_or(MALFORMED)?.copy_from_slice(SERVER_CONTEXT);
    content.get_mut(hash_at..end).ok_or(MALFORMED)?.copy_from_slice(transcript_hash);
    verifier(algorithm).verify(key.as_bytes(), scheme, content.get(..end).ok_or(MALFORMED)?, signature)
}
