//! RFC 5246's key schedule: PRF, master secrets, keys, Finished.

use hmac::digest::KeyInit;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256, Sha384};
use zeroize::Zeroizing;

use super::Cause;

/// Bytes of a master secret.
pub const MASTER_BYTES: usize = 48;
/// Bytes of a Finished message's verify_data.
pub const VERIFY_BYTES: usize = 12;
/// Bytes of a GCM nonce's implicit part, RFC 5288.
pub const SALT_BYTES: usize = 4;
/// Bytes of the longer hash, SHA-384.
pub const HASH_MOST_BYTES: usize = 48;
/// Bytes of an AES-128 and an AES-256 key.
const AES_128_BYTES: usize = 16;
const AES_256_BYTES: usize = 32;
/// The longest key block: two AES-256 keys and two salts.
pub const KEY_BLOCK_MOST_BYTES: usize = 2 * (AES_256_BYTES + SALT_BYTES);

/// A master secret, wiped when dropped.
pub type Master = Zeroizing<[u8; MASTER_BYTES]>;

/// The hash a suite's PRF and Finished use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
}

/// The suites offered, in the order offered: ECDHE with AES-GCM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suite {
    EcdsaAes128,
    RsaAes128,
    EcdsaAes256,
    RsaAes256,
}

impl Suite {
    /// AES-128 first: the console has no AES instructions.
    pub const OFFERED: [Suite; 4] = [Suite::EcdsaAes128, Suite::RsaAes128, Suite::EcdsaAes256, Suite::RsaAes256];

    pub const fn code(self) -> u16 {
        match self {
            Suite::EcdsaAes128 => 0xC02B,
            Suite::RsaAes128 => 0xC02F,
            Suite::EcdsaAes256 => 0xC02C,
            Suite::RsaAes256 => 0xC030,
        }
    }

    pub fn of(code: u16) -> Option<Suite> {
        Suite::OFFERED.into_iter().find(|suite| suite.code() == code)
    }

    pub const fn hash(self) -> Hash {
        match self {
            Suite::EcdsaAes128 | Suite::RsaAes128 => Hash::Sha256,
            Suite::EcdsaAes256 | Suite::RsaAes256 => Hash::Sha384,
        }
    }

    pub const fn key_bytes(self) -> usize {
        match self {
            Suite::EcdsaAes128 | Suite::RsaAes128 => AES_128_BYTES,
            Suite::EcdsaAes256 | Suite::RsaAes256 => AES_256_BYTES,
        }
    }

    /// Its IANA name, for the debug log.
    pub const fn name(self) -> &'static str {
        match self {
            Suite::EcdsaAes128 => "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256",
            Suite::RsaAes128 => "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256",
            Suite::EcdsaAes256 => "TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384",
            Suite::RsaAes256 => "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384",
        }
    }
}

/// RFC 5246's P_hash over `label` and the seeds joined.
#[optimize(size)]
fn p_hash<M: Mac + KeyInit + Clone>(secret: &[u8], label: &[u8], seeds: &[&[u8]], out: &mut [u8]) -> Result<(), Cause> {
    let keyed = <M as KeyInit>::new_from_slice(secret).map_err(|_| Cause::Internal)?;
    let with_seed = |mut mac: M| {
        mac.update(label);
        seeds.iter().for_each(|seed| mac.update(seed));
        mac
    };
    // A(1); each later A(i) is the HMAC of A(i-1).
    let mut chain = Zeroizing::new(with_seed(keyed.clone()).finalize().into_bytes());
    for part in out.chunks_mut(chain.len()) {
        let mut mac = keyed.clone();
        mac.update(&chain);
        let block = Zeroizing::new(with_seed(mac).finalize().into_bytes());
        part.copy_from_slice(&block[..part.len()]);
        let mut mac = keyed.clone();
        mac.update(&chain);
        chain = Zeroizing::new(mac.finalize().into_bytes());
    }
    Ok(())
}

/// The PRF: `out` filled from `secret`, `label` and the seeds.
#[optimize(size)]
pub fn prf(hash: Hash, secret: &[u8], label: &[u8], seeds: &[&[u8]], out: &mut [u8]) -> Result<(), Cause> {
    match hash {
        Hash::Sha256 => p_hash::<Hmac<Sha256>>(secret, label, seeds, out),
        Hash::Sha384 => p_hash::<Hmac<Sha384>>(secret, label, seeds, out),
    }
}

/// RFC 5246's master secret, bound to both randoms.
#[optimize(size)]
pub fn master_secret(
    hash: Hash,
    pre_master: &[u8],
    client_random: &[u8],
    server_random: &[u8],
) -> Result<Master, Cause> {
    let mut master = Zeroizing::new([0; MASTER_BYTES]);
    prf(hash, pre_master, b"master secret", &[client_random, server_random], master.as_mut())?;
    Ok(master)
}

/// RFC 7627's master secret, bound to the handshake's hash.
#[optimize(size)]
pub fn extended_master_secret(hash: Hash, pre_master: &[u8], session_hash: &[u8]) -> Result<Master, Cause> {
    let mut master = Zeroizing::new([0; MASTER_BYTES]);
    prf(hash, pre_master, b"extended master secret", &[session_hash], master.as_mut())?;
    Ok(master)
}

/// Each side's write key and salt, from the key block.
pub struct Keys {
    block: Zeroizing<[u8; KEY_BLOCK_MOST_BYTES]>,
    key_bytes: usize,
}

impl Keys {
    /// GCM takes no MAC keys: write keys come first.
    #[optimize(size)]
    pub fn expand(suite: Suite, master: &Master, client_random: &[u8], server_random: &[u8]) -> Result<Keys, Cause> {
        let key_bytes = suite.key_bytes();
        let mut block = Zeroizing::new([0; KEY_BLOCK_MOST_BYTES]);
        let used = &mut block[..2 * (key_bytes + SALT_BYTES)];
        prf(suite.hash(), master.as_ref(), b"key expansion", &[server_random, client_random], used)?;
        Ok(Keys { block, key_bytes })
    }

    pub fn client_key(&self) -> &[u8] {
        &self.block[..self.key_bytes]
    }

    pub fn server_key(&self) -> &[u8] {
        &self.block[self.key_bytes..2 * self.key_bytes]
    }

    pub fn client_salt(&self) -> &[u8] {
        &self.block[2 * self.key_bytes..2 * self.key_bytes + SALT_BYTES]
    }

    pub fn server_salt(&self) -> &[u8] {
        &self.block[2 * self.key_bytes + SALT_BYTES..2 * (self.key_bytes + SALT_BYTES)]
    }
}

/// Which side a Finished message speaks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Client,
    Server,
}

/// The verify_data of RFC 5246 7.4.9 over the handshake's hash.
#[optimize(size)]
pub fn verify_data(
    hash: Hash,
    master: &Master,
    side: Side,
    handshake_hash: &[u8],
) -> Result<[u8; VERIFY_BYTES], Cause> {
    let label: &[u8] = match side {
        Side::Client => b"client finished",
        Side::Server => b"server finished",
    };
    let mut verify = [0; VERIFY_BYTES];
    prf(hash, master.as_ref(), label, &[handshake_hash], &mut verify)?;
    Ok(verify)
}

/// A hash of the handshake so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hashed {
    bytes: [u8; HASH_MOST_BYTES],
    length: usize,
}

impl AsRef<[u8]> for Hashed {
    fn as_ref(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}

/// The handshake's running hash, both kinds until a suite picks.
#[derive(Clone)]
pub struct Transcript {
    sha256: Option<Sha256>,
    sha384: Option<Sha384>,
}

impl Default for Transcript {
    fn default() -> Transcript {
        Transcript { sha256: Some(Sha256::new()), sha384: Some(Sha384::new()) }
    }
}

impl Transcript {
    #[optimize(size)]
    pub fn update(&mut self, bytes: &[u8]) {
        if let Some(sha256) = &mut self.sha256 {
            sha256.update(bytes);
        }
        if let Some(sha384) = &mut self.sha384 {
            sha384.update(bytes);
        }
    }

    /// Keeps only `hash`, once the server chose a suite.
    #[optimize(size)]
    pub fn keep(&mut self, hash: Hash) {
        match hash {
            Hash::Sha256 => self.sha384 = None,
            Hash::Sha384 => self.sha256 = None,
        }
    }

    /// The hash so far; none if `hash` was dropped.
    #[optimize(size)]
    pub fn hash(&self, hash: Hash) -> Option<Hashed> {
        let (mut bytes, length) = ([0; HASH_MOST_BYTES], hash.bytes());
        let digest = &mut bytes[..length];
        match hash {
            Hash::Sha256 => digest.copy_from_slice(&self.sha256.clone()?.finalize()),
            Hash::Sha384 => digest.copy_from_slice(&self.sha384.clone()?.finalize()),
        }
        Some(Hashed { bytes, length })
    }
}

impl Hash {
    /// Bytes of one digest.
    pub const fn bytes(self) -> usize {
        match self {
            Hash::Sha256 => 32,
            Hash::Sha384 => HASH_MOST_BYTES,
        }
    }
}
