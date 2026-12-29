//! Ed25519 signatures over the files the app publishes.

use ed25519_compact::{PublicKey, Signature};

use crate::bytes::hex;
use crate::version::Version;

/// Added to a file's name for its signature's.
const SIGNATURE_SUFFIX: &str = ".sig";
/// Bytes of a raw signature.
pub const SIGNATURE_BYTES: usize = Signature::BYTES;

/// The key the app's releases are signed with.
pub const RELEASE_KEY: Key = Key([
    0x52, 0x63, 0x09, 0x9f, 0x42, 0x93, 0x35, 0xf2, 0x47, 0xb7, 0x4f, 0x1d, 0x16, 0x36, 0x30, 0x72, 0x01, 0x88, 0xe6,
    0xb6, 0x96, 0x9f, 0x9e, 0xd3, 0x05, 0x73, 0x42, 0x55, 0x54, 0xf7, 0x18, 0xfc,
]);

/// The key the homebrew table's hash is signed with.
pub const TABLE_KEY: Key = Key([
    0x8d, 0x38, 0x0c, 0x04, 0xe6, 0x4f, 0x53, 0xfe, 0x48, 0xb8, 0x61, 0xe1, 0x98, 0xf7, 0x4a, 0x74, 0x45, 0xc5, 0xe3,
    0x2a, 0x07, 0xd1, 0x82, 0x36, 0x31, 0x34, 0x44, 0x8d, 0x46, 0x71, 0x15, 0x17,
]);

/// The key the games table's hash is signed with.
pub const GAMES_KEY: Key = Key([
    0xae, 0x37, 0x0d, 0xe0, 0xcd, 0x1e, 0x0d, 0x6d, 0x08, 0x3b, 0x7a, 0xdd, 0xcd, 0xfa, 0xcb, 0x74, 0xa0, 0xbf, 0xd5,
    0x17, 0x2c, 0x8c, 0x4d, 0x41, 0x7a, 0xda, 0xe7, 0x45, 0xa5, 0x31, 0xbf, 0xb8,
]);

/// The key the store extras index is signed with.
pub const EXTRAS_KEY: Key = Key([
    0x16, 0x3c, 0xd6, 0x84, 0xcb, 0x11, 0x04, 0xd7, 0x8e, 0x22, 0x7a, 0x23, 0x26, 0x3b, 0xcd, 0x2c, 0xf7, 0x2c, 0x49,
    0x00, 0x5b, 0x85, 0xbb, 0x1f, 0xd1, 0x91, 0x28, 0xe7, 0xf0, 0x81, 0xc3, 0xc4,
]);

/// The key the retro catalog index is signed with.
pub const RETRO_KEY: Key = Key([
    0x31, 0xfd, 0x1e, 0xc4, 0xab, 0x74, 0x11, 0xc5, 0x4c, 0xa6, 0x66, 0x91, 0xad, 0x12, 0x3c, 0x28, 0xbf, 0x52, 0x52,
    0x91, 0x8f, 0x27, 0x1f, 0x94, 0x98, 0xac, 0xb8, 0xa3, 0xaa, 0x44, 0xe3, 0x0e,
]);

/// The key the core template manifest is signed with.
pub const CORES_KEY: Key = Key([
    0x1d, 0x74, 0x8e, 0x80, 0xfc, 0x1b, 0x31, 0xfe, 0x08, 0x65, 0x81, 0xb8, 0xa4, 0x3a, 0xc5, 0xef, 0x5d, 0x53, 0x71,
    0x60, 0x78, 0xb8, 0x0a, 0xae, 0xbb, 0xa9, 0xff, 0x62, 0xee, 0x4a, 0xe6, 0x4c,
]);

/// The keys the app trusts.
pub const KEYS: Keys = Keys { release: RELEASE_KEY, table: TABLE_KEY, games: GAMES_KEY };

/// An Ed25519 public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(pub [u8; PublicKey::BYTES]);

/// What each published file must be signed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    /// The app's own releases.
    pub release: Key,
    /// The homebrew table.
    pub table: Key,
    /// The games table.
    pub games: Key,
}

impl Key {
    /// Whether `signature` is this key's, over exactly `file`.
    #[optimize(size)]
    pub fn has_signed(&self, file: &[u8], signature: &[u8]) -> bool {
        let Ok(signature) = Signature::from_slice(signature) else { return false };
        PublicKey::new(self.0).verify(file, &signature).is_ok()
    }
}

/// A release, as its signed version line names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// Its package's SHA-256, in hex.
    package_sha256: String,
}

impl Release {
    /// The release `line` names, once `key` signed it.
    pub fn vouched(key: &Key, line: &str, signature: &[u8]) -> Option<Release> {
        let (version, package_sha256) = line.split_once('\t')?;
        let version = Version::parse(version)?;
        let file = format!("{line}\n");
        key.has_signed(file.as_bytes(), signature).then(|| Release { version, package_sha256: package_sha256.into() })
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
