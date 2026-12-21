//! RSA keys on one prime, so tests can sign.

use crypto_bigint::modular::runtime_mod::{DynResidue, DynResidueParams};
use crypto_bigint::{Limb, NonZero, U2048, U3072, U4096, U8192, Uint};
use sha2::{Digest, Sha256, Sha384, Sha512};

use super::build::{bit_string, integer, oid, sequence, tlv};
use super::{Hash, fixture_lines, hex};

/// Bit lengths, then primes OpenSSL made, in hex.
const PRIMES: &str = include_str!("../fixtures/primes.txt");
/// rsaEncryption, with its NULL parameters.
pub const RSA_KEY: &[u8] = &[0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01, 0x05, 0x00];
const NULL: &[u8] = &[0x05, 0x00];
const BYTE_BITS: usize = 8;

/// RSA on a prime p, where 1/e mod p−1 signs.
pub struct PrimeKey {
    /// Big-endian with no leading zero, as long as signatures.
    pub modulus: Vec<u8>,
    pub exponent: u32,
    private: Vec<u8>,
}

impl PrimeKey {
    /// The key on the listed prime of `bits` bits.
    pub fn new(bits: usize, exponent: u32) -> PrimeKey {
        let modulus = prime(bits);
        let private = inverse(exponent, &modulus);
        PrimeKey { modulus, exponent, private }
    }

    /// Bytes of the modulus, and so of each signature.
    pub fn length(&self) -> usize {
        self.modulus.len()
    }

    pub fn bits(&self) -> usize {
        self.modulus.len() * BYTE_BITS - self.modulus[0].leading_zeros() as usize
    }

    /// The RSAPublicKey a SubjectPublicKeyInfo's BIT STRING holds.
    pub fn public(&self) -> Vec<u8> {
        sequence(&[&integer(&self.modulus), &integer(&self.exponent.to_be_bytes())])
    }

    pub fn key_info(&self) -> Vec<u8> {
        sequence(&[&sequence(&[RSA_KEY]), &bit_string(&self.public())])
    }

    /// The signature that opens to `block`, which must fit.
    pub fn raw(&self, block: &[u8]) -> Vec<u8> {
        self.try_raw(block).expect("a block as long as the modulus and below it")
    }

    /// `raw`, or none when `block` is not below the modulus.
    pub fn try_raw(&self, block: &[u8]) -> Option<Vec<u8>> {
        let fits = block.len() == self.length() && block < self.modulus.as_slice();
        fits.then(|| {
            let signature = reference(&self.modulus, &self.private, block);
            assert_eq!(reference(&self.modulus, &self.exponent.to_be_bytes(), &signature), block);
            signature
        })
    }

    /// Its PKCS1-v1_5 signature over `message`.
    pub fn sign(&self, message: &[u8], hash: Hash) -> Vec<u8> {
        self.raw(&pkcs1_block(self.length(), &digest_info(hash, &hash_of(hash, &[message]))))
    }
}

/// The listed prime of `bits` bits, big-endian.
fn prime(bits: usize) -> Vec<u8> {
    let wanted = bits.to_string();
    let listed = fixture_lines(PRIMES).find_map(|line| line.strip_prefix(&wanted)?.strip_prefix(' '));
    hex(listed.unwrap_or_else(|| panic!("no prime of {bits} bits")))
}

/// 1/`exponent` modulo `modulus` − 1, as long as the modulus.
fn inverse(exponent: u32, modulus: &[u8]) -> Vec<u8> {
    let mut order = modulus.to_vec();
    *order.last_mut().unwrap() -= 1;
    let exponent = u64::from(exponent);
    let left = order.iter().fold(0, |rest, byte| (rest << BYTE_BITS | u64::from(*byte)) % exponent);
    let times = (1..exponent).find(|times| (1 + times * left) % exponent == 0).expect("e prime to p - 1");
    let product = number::<{ U8192::LIMBS }>(&order).wrapping_mul(&U8192::from_u64(times)).wrapping_add(&U8192::ONE);
    let (private, rest) = product.div_rem(&NonZero::new(U8192::from_u64(exponent)).unwrap());
    assert_eq!(rest, U8192::ZERO);
    digits(&private, modulus.len())
}

/// Big-endian `bytes` as a number of `LIMBS` limbs.
pub fn number<const LIMBS: usize>(bytes: &[u8]) -> Uint<LIMBS> {
    Uint::<LIMBS>::from_be_slice(&[&vec![0; Uint::<LIMBS>::BYTES - bytes.len()][..], bytes].concat())
}

/// `value`'s last `length` big-endian bytes; those above are zero.
pub fn digits<const LIMBS: usize>(value: &Uint<LIMBS>, length: usize) -> Vec<u8> {
    let all: Vec<u8> = value.as_words().iter().rev().flat_map(|word| word.to_be_bytes()).collect();
    let (high, low) = all.split_at(all.len() - length);
    assert!(high.iter().all(|byte| *byte == 0), "does not fit {length} bytes");
    low.to_vec()
}

/// `base` to `exponent` modulo `modulus`, big-endian, by the package's residues.
pub fn reference(modulus: &[u8], exponent: &[u8], base: &[u8]) -> Vec<u8> {
    references(modulus, &[(exponent, base)]).remove(0)
}

/// `reference` for each exponent and base, sharing one setup.
pub fn references(modulus: &[u8], pairs: &[(&[u8], &[u8])]) -> Vec<Vec<u8>> {
    // One limb past each width `power` uses: none shared.
    match modulus.len() {
        length if length <= U2048::BYTES + Limb::BYTES => residues::<{ U2048::LIMBS + 1 }>(modulus, pairs),
        length if length <= U3072::BYTES + Limb::BYTES => residues::<{ U3072::LIMBS + 1 }>(modulus, pairs),
        _ => residues::<{ U4096::LIMBS + 1 }>(modulus, pairs),
    }
}

fn residues<const LIMBS: usize>(modulus: &[u8], pairs: &[(&[u8], &[u8])]) -> Vec<Vec<u8>> {
    let parameters = DynResidueParams::new(&number::<LIMBS>(modulus));
    let raise = |(exponent, base): &(&[u8], &[u8])| {
        let residue = DynResidue::new(&number::<LIMBS>(base), parameters);
        let raised = residue.pow_bounded_exp(&number::<LIMBS>(exponent), exponent.len() * BYTE_BITS);
        digits(&raised.retrieve(), modulus.len())
    };
    pairs.iter().map(raise).collect()
}

/// The `hash` of `parts`, joined, by the package itself.
pub fn hash_of(hash: Hash, parts: &[&[u8]]) -> Vec<u8> {
    match hash {
        Hash::Sha256 => parts.iter().fold(Sha256::new(), Digest::chain_update).finalize().to_vec(),
        Hash::Sha384 => parts.iter().fold(Sha384::new(), Digest::chain_update).finalize().to_vec(),
        Hash::Sha512 => parts.iter().fold(Sha512::new(), Digest::chain_update).finalize().to_vec(),
    }
}

/// The contents of `hash`'s NIST identifier, 2.16.840.1.101.3.4.2.x.
pub fn hash_oid(hash: Hash) -> Vec<u8> {
    let last = match hash {
        Hash::Sha256 => 1,
        Hash::Sha384 => 2,
        Hash::Sha512 => 3,
    };
    vec![0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, last]
}

/// DigestInfo for `hash` over `digest`, built from its parts.
pub fn digest_info(hash: Hash, digest: &[u8]) -> Vec<u8> {
    sequence(&[&sequence(&[&oid(&hash_oid(hash)), NULL]), &tlv(0x04, digest)])
}

/// EMSA-PKCS1-v1_5 of `info` in `length` bytes, by RFC 8017 9.2.
pub fn pkcs1_block(length: usize, info: &[u8]) -> Vec<u8> {
    [&[0x00, 0x01][..], &vec![0xFF; length - info.len() - 3], &[0x00], info].concat()
}

/// sha2WithRSAEncryption for `hash`, with NULL parameters.
pub fn rsa_algorithm(hash: Hash) -> Vec<u8> {
    let last = match hash {
        Hash::Sha256 => 0x0B,
        Hash::Sha384 => 0x0C,
        Hash::Sha512 => 0x0D,
    };
    sequence(&[&oid(&[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, last]), NULL])
}
