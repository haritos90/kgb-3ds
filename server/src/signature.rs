//! Ed25519 signatures over the files the app publishes.

use ed25519_compact::{PublicKey, Signature};

use crate::bytes::hex;

/// Added to a file's name for its signature's.
const SIGNATURE_SUFFIX: &str = ".sig";
/// Bytes of a raw signature.
pub const SIGNATURE_BYTES: usize = Signature::BYTES;

/// The key releases and the homebrew table are signed with.
pub const RELEASE_KEY: Key = Key([
    0x52, 0x63, 0x09, 0x9f, 0x42, 0x93, 0x35, 0xf2, 0x47, 0xb7, 0x4f, 0x1d, 0x16, 0x36, 0x30, 0x72, 0x01, 0x88, 0xe6,
    0xb6, 0x96, 0x9f, 0x9e, 0xd3, 0x05, 0x73, 0x42, 0x55, 0x54, 0xf7, 0x18, 0xfc,
]);

/// An Ed25519 public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(pub [u8; PublicKey::BYTES]);

impl Key {
    /// Whether `signature` is this key's, over exactly `file`.
    pub fn has_signed(&self, file: &[u8], signature: &[u8]) -> bool {
        let Ok(signature) = Signature::from_slice(signature) else { return false };
        PublicKey::new(self.0).verify(file, &signature).is_ok()
    }
}

/// A release, as its signed version line names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Its package's SHA-256, in hex.
    package_sha256: String,
}

impl Release {
    /// The release `line` names, once `key` signed it.
    pub fn vouched(key: &Key, line: &str, signature: &[u8]) -> Option<Release> {
        let (_, package_sha256) = line.split_once('\t')?;
        let file = format!("{line}\n");
        key.has_signed(file.as_bytes(), signature).then(|| Release { package_sha256: package_sha256.into() })
    }

    /// Whether `digest` is the SHA-256 of its package.
    pub fn is_package(&self, digest: &[u8]) -> bool {
        hex(digest).eq_ignore_ascii_case(&self.package_sha256)
    }
}

/// Where the signature of the file at `path` sits.
pub fn signature_path(path: &str) -> String {
    format!("{path}{SIGNATURE_SUFFIX}")
}

#[cfg(test)]
pub(crate) mod tests;
