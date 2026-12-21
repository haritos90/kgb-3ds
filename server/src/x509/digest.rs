//! The SHA-2 hashes the schemes name, run by name.

use sha2::{Sha256, Sha384, Sha512};

use super::key::Hash;

/// The longest output, SHA-512's.
const HASH_BYTES_MAX: usize = 64;

/// One hash's output, held in the first `length` bytes.
pub(super) struct Hashed {
    bytes: [u8; HASH_BYTES_MAX],
    length: usize,
}

impl Hashed {
    /// The `hash` of `parts`, joined in order.
    #[optimize(size)]
    pub fn of(hash: Hash, parts: &[&[u8]]) -> Hashed {
        match hash {
            Hash::Sha256 => Hashed::by::<Sha256>(parts),
            Hash::Sha384 => Hashed::by::<Sha384>(parts),
            Hash::Sha512 => Hashed::by::<Sha512>(parts),
        }
    }

    #[optimize(size)]
    fn by<D: sha2::Digest>(parts: &[&[u8]]) -> Hashed {
        let output = parts.iter().fold(D::new(), D::chain_update).finalize();
        let mut bytes = [0; HASH_BYTES_MAX];
        bytes.iter_mut().zip(output.iter()).for_each(|(kept, byte)| *kept = *byte);
        Hashed { bytes, length: output.len().min(HASH_BYTES_MAX) }
    }

    #[optimize(size)]
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.length).unwrap_or_default()
    }
}

/// Bytes of `hash`'s output.
#[optimize(size)]
pub(super) fn output_bytes(hash: Hash) -> usize {
    match hash {
        Hash::Sha256 => 32,
        Hash::Sha384 => 48,
        Hash::Sha512 => HASH_BYTES_MAX,
    }
}
