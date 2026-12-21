//! An NCCH's own encryption, from the flags in its header.

/// Where the header keeps its magic.
pub const MAGIC_AT: usize = 0x100;
const MAGIC: &[u8] = b"NCCH";
/// The flag byte that says how the partitions are encrypted.
const CRYPTO_FLAGS_AT: usize = 0x18F;
const NO_CRYPTO: u8 = 0x04;
/// The second key comes from the title's seed.
const SEED: u8 = 0x20;
/// The header from its magic through the crypto flags.
pub const FLAGS_BYTES: usize = CRYPTO_FLAGS_AT + 1 - MAGIC_AT;

/// How a title's partitions are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encryption {
    Decrypted,
    Encrypted,
    /// Encrypted with a key made from the title's seed.
    Seed,
}

impl Encryption {
    /// From `head`, the header's bytes from its magic on.
    pub fn of(head: &[u8]) -> Option<Encryption> {
        (head.get(..MAGIC.len())? == MAGIC).then_some(())?;
        let flags = *head.get(CRYPTO_FLAGS_AT - MAGIC_AT)?;
        Some(match flags {
            _ if flags & NO_CRYPTO != 0 => Encryption::Decrypted,
            _ if flags & SEED != 0 => Encryption::Seed,
            _ => Encryption::Encrypted,
        })
    }

    /// From a whole header, read from its start.
    pub fn of_header(header: &[u8]) -> Option<Encryption> {
        Encryption::of(header.get(MAGIC_AT..)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header whose crypto flags are `flags`.
    fn header(flags: u8) -> Vec<u8> {
        let mut header = vec![0u8; 0x200];
        header[MAGIC_AT..MAGIC_AT + 4].copy_from_slice(MAGIC);
        header[CRYPTO_FLAGS_AT] = flags;
        header
    }

    #[test]
    fn the_flags_say_decrypted_encrypted_or_seeded() {
        assert_eq!(Encryption::of_header(&header(0x04)), Some(Encryption::Decrypted));
        // Fixed key and no crypto: makerom's default for homebrew.
        assert_eq!(Encryption::of_header(&header(0x05)), Some(Encryption::Decrypted));
        assert_eq!(Encryption::of_header(&header(0x00)), Some(Encryption::Encrypted));
        assert_eq!(Encryption::of_header(&header(0x20)), Some(Encryption::Seed));
    }

    #[test]
    fn a_header_without_its_magic_or_flags_tells_nothing() {
        let mut bare = header(0x04);
        bare[MAGIC_AT] = b'X';
        assert_eq!(Encryption::of_header(&bare), None);
        assert_eq!(Encryption::of_header(&header(0x04)[..CRYPTO_FLAGS_AT]), None);
        assert_eq!(Encryption::of(&header(0x20)[MAGIC_AT..MAGIC_AT + FLAGS_BYTES]), Some(Encryption::Seed));
    }
}
