//! Public keys and signature schemes, known by their DER identifiers.

use super::cursor::{self, BIT_STRING, Cursor, SEQUENCE};
use super::refusal::Refusal;

/// AlgorithmIdentifier contents, identifier and parameters, of each scheme.
const SCHEMES: [(&[u8], Scheme); 15] = [
    (&[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02], Scheme::Ecdsa(Hash::Sha256)),
    (&[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x03], Scheme::Ecdsa(Hash::Sha384)),
    (&[0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x04], Scheme::Ecdsa(Hash::Sha512)),
    (&[0x06, 0x03, 0x2B, 0x65, 0x70], Scheme::Ed25519),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0B, 0x05, 0x00], Scheme::RsaPkcs1(Hash::Sha256)),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0C, 0x05, 0x00], Scheme::RsaPkcs1(Hash::Sha384)),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0D, 0x05, 0x00], Scheme::RsaPkcs1(Hash::Sha512)),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0B], Scheme::RsaPkcs1(Hash::Sha256)),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0C], Scheme::RsaPkcs1(Hash::Sha384)),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0D], Scheme::RsaPkcs1(Hash::Sha512)),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x05, 0x05, 0x00], Scheme::Sha1),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x05], Scheme::Sha1),
    (&[0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x01], Scheme::Sha1),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x04, 0x05, 0x00], Scheme::Md5),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x04], Scheme::Md5),
];
/// The identifier of RSASSA-PSS, whose parameters follow it.
const RSA_PSS: &[u8] = &[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0A];

/// AlgorithmIdentifier contents of each kind of public key.
const KEYS: [(&[u8], Algorithm); 4] = [
    (
        &[
            0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01,
            0x07,
        ],
        Algorithm::EcdsaP256,
    ),
    (
        &[0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x05, 0x2B, 0x81, 0x04, 0x00, 0x22],
        Algorithm::EcdsaP384,
    ),
    (&[0x06, 0x03, 0x2B, 0x65, 0x70], Algorithm::Ed25519),
    (&[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01, 0x05, 0x00], Algorithm::Rsa),
];

/// Signature algorithms by key, each verified by one implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    EcdsaP256,
    EcdsaP384,
    Ed25519,
    /// RSA of any size and padding.
    Rsa,
    /// Any other, such as P-521, DSA or Ed448.
    Other,
}

/// Hashes a signature is made over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

/// How a signature is made, named by certificate or handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Ecdsa(Hash),
    Ed25519,
    RsaPkcs1(Hash),
    /// MGF1 over the same hash; salt as long as it.
    RsaPss(Hash),
    /// RSASSA-PSS as a certificate names it, whatever its parameters.
    RsaPssCertificate,
    /// Any signature over SHA-1, whose collisions are made to order.
    Sha1,
    /// Any signature over MD5, whose collisions are made to order.
    Md5,
    /// A form no implementation takes, such as SHA-224.
    Other,
}

impl Scheme {
    /// The scheme an AlgorithmIdentifier's contents name.
    #[optimize(size)]
    pub(super) fn named(identifier: &[u8]) -> Scheme {
        if identifier.starts_with(RSA_PSS) {
            return Scheme::RsaPssCertificate;
        }
        SCHEMES.iter().find(|(known, _)| *known == identifier).map_or(Scheme::Other, |(_, scheme)| *scheme)
    }
}

/// A public key: its algorithm and its bytes.
#[derive(Clone, Copy, Debug)]
pub(super) struct PublicKey<'a> {
    pub algorithm: Algorithm,
    pub bytes: &'a [u8],
}

impl<'a> PublicKey<'a> {
    /// The key a whole SubjectPublicKeyInfo holds.
    #[optimize(size)]
    pub fn read(info: &'a [u8]) -> Result<PublicKey<'a>, Refusal> {
        let mut fields = Cursor::new(cursor::only(info, SEQUENCE)?.value)?;
        let identifier = fields.read(SEQUENCE)?.value;
        let bytes = cursor::whole_bytes(fields.read(BIT_STRING)?.value)?;
        fields.finish()?;
        let known = KEYS.iter().find(|(known, _)| *known == identifier);
        Ok(PublicKey { algorithm: known.map_or(Algorithm::Other, |(_, algorithm)| *algorithm), bytes })
    }
}
