//! Checks a TLS server's certificates and handshake signature.

mod certificate;
mod cursor;
mod digest;
mod handshake;
mod host;
mod kept;
mod key;
mod path;
mod power;
mod refusal;
mod rsa;
mod verify;

use self::certificate::Certificate;
use self::kept::{ChainHash, Floors, Kept};
use self::key::PublicKey;
use self::path::Sent;
use self::refusal::TOO_LARGE;
use self::rsa::RsaPublicKey;

pub use self::handshake::check_certificate_verify;
pub use self::kept::{Passed, Searched};
pub use self::key::{Algorithm, Hash, Scheme};
pub use self::refusal::{Refusal, RsaKey, Unsupported, Untrusted};
pub use self::verify::{EcdsaP256, EcdsaP384, Ed25519, Rsa, Unknown, Verify, verifier};

/// Certificates one chain may hold.
pub const CHAIN_CERTS_MAX: usize = 8;
/// Bytes of all the certificates in one chain.
pub const CHAIN_BYTES_MAX: usize = 16_384;
/// Bytes of one certificate.
pub const CERT_BYTES_MAX: usize = 8_192;
/// Extensions in one certificate.
pub const EXTENSIONS_MAX: usize = 24;
/// Alternative names in one certificate.
pub const NAMES_MAX: usize = 128;
/// Signatures one search may check before it refuses.
pub const SIGNATURE_CHECKS_MAX: usize = 16;
/// The longest leaf key kept: RSA-4096 with a 17-bit exponent.
const LEAF_KEY_BYTES: usize = 526;

/// A carried root: subject name and SubjectPublicKeyInfo, both whole DER.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Root<'a> {
    pub subject: &'a [u8],
    pub key: &'a [u8],
    /// Leaves whose validity starts later are refused; seconds since 1970.
    pub distrust_after: Option<u64>,
    /// Authorities a path may hold below the root.
    pub path_length: Option<u32>,
}

impl<'a> Root<'a> {
    /// The root a whole certificate stands for, path length included.
    #[optimize(size)]
    pub fn of(certificate: &'a [u8]) -> Result<Root<'a>, Refusal> {
        let read = Certificate::read(certificate)?;
        let path_length = read.extensions.basic_constraints.and_then(|constraints| constraints.path_length);
        Ok(Root { subject: read.subject, key: read.key_info, distrust_after: None, path_length })
    }
}

/// The leaf's key, copied out of the chain for CertificateVerify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeafKey {
    algorithm: Algorithm,
    bytes: [u8; LEAF_KEY_BYTES],
    length: usize,
}

impl LeafKey {
    /// Copies `key`, checked if RSA; too long refuses as unsupported.
    #[optimize(size)]
    fn copy(key: &PublicKey<'_>) -> Result<LeafKey, Refusal> {
        if key.algorithm == Algorithm::Rsa {
            RsaPublicKey::read(key.bytes)?;
        }
        let mut bytes = [0; LEAF_KEY_BYTES];
        let kept = bytes.get_mut(..key.bytes.len()).ok_or(Unsupported::Algorithm(key.algorithm))?;
        kept.copy_from_slice(key.bytes);
        Ok(LeafKey { algorithm: key.algorithm, bytes, length: key.bytes.len() })
    }

    #[optimize(size)]
    pub fn algorithm(&self) -> Algorithm {
        self.algorithm
    }

    #[optimize(size)]
    fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.length).unwrap_or_default()
    }
}

/// Carried roots, and the chains that passed against them alone.
#[derive(Debug, Default)]
pub struct Roots<'a> {
    list: Vec<Root<'a>>,
    /// Subjects NSS limits by name, refused in any sent authority.
    limited: Vec<&'a [u8]>,
    kept: Kept,
}

impl<'a> Roots<'a> {
    #[optimize(size)]
    pub fn new(list: Vec<Root<'a>>, limited: Vec<&'a [u8]>) -> Roots<'a> {
        Roots { list, limited, kept: Kept::default() }
    }

    /// Checks a server's chain, leaf first, for `host` at `floor`.
    #[optimize(size)]
    pub fn check(&self, chain: &[&[u8]], host: &str, floor: u64) -> Result<(LeafKey, Passed<'_>), Refusal> {
        let bytes = chain.iter().fold(0_usize, |total, certificate| total.saturating_add(certificate.len()));
        if chain.len() > CHAIN_CERTS_MAX || bytes > CHAIN_BYTES_MAX {
            return Err(TOO_LARGE);
        }
        let sent: Sent<'_> = std::array::from_fn(|at| chain.get(at).map(|certificate| Certificate::read(certificate)));
        let ([Some(leaf), authorities @ ..], [leaf_der, ..]) = (&sent, chain) else {
            return Err(Refusal::NoCertificate);
        };
        if authorities.iter().flatten().flatten().any(|authority| self.limited.contains(&authority.subject)) {
            return Err(Unsupported::NameConstraints.into());
        }
        let leaf = leaf.as_ref().map_err(|refusal| *refusal)?;
        path::check_leaf(leaf)?;
        host::check(leaf.extensions.names, host)?;
        if leaf.not_after < floor {
            return Err(Refusal::Expired);
        }
        let hash = ChainHash::of(chain);
        let found = if self.kept.holds(&hash, floor) {
            None
        } else {
            let until = path::find(leaf, certificate::issued(leaf_der)?, &sent, &self.list, floor)?;
            Some(Floors { from: floor, until })
        };
        Ok((LeafKey::copy(&leaf.key)?, Passed { kept: &self.kept, chain: hash, found }))
    }

    /// Forgets every chain that passed.
    #[optimize(size)]
    pub fn forget_all(&self) {
        self.kept.forget_all();
    }
}

#[cfg(test)]
pub(crate) mod tests;
