//! RSASSA-PSS against an encoder written here from RFC 8017 9.1.1.

use super::prime::{PrimeKey, hash_of};
use super::*;

/// What a TLS 1.3 server signs, here.
const MESSAGE: &[u8] = b"what a TLS 1.3 server signs";
/// Bit lengths whose remainders by eight differ, at each width.
const SIZES: [usize; 11] = [2048, 2049, 2050, 2055, 2056, 2057, 3072, 3073, 4089, 4095, 4096];
/// Exponents the passing signatures take in turn.
const EXPONENTS: [u32; 3] = [3, 65_537, 0x1_FFFF];
/// Zero bytes that open M' before it is hashed.
const PREFIX_ZEROS: usize = 8;
/// Changes that at some sizes vanish or exceed the modulus.
const MAY_NOT_EXIST: [&str; 4] =
    ["emBits = modBits", "emBits = modBits - 2", "leading byte 01", "lowest must-be-zero bit of masked DB set"];

/// One encoding's choices; `Pss::new` makes the one TLS 1.3 asks.
#[derive(Clone)]
struct Pss {
    hash: Hash,
    mgf: Hash,
    salt: Vec<u8>,
    /// The salt hashed into H, if not DB's.
    hashed_salt: Option<Vec<u8>>,
    with_zeros: bool,
    separator: u8,
    trailer: u8,
    /// emBits less modBits − 1.
    bits_delta: isize,
    set_top_bit: bool,
    /// A padding byte made nonzero.
    poke: Option<usize>,
    flip_hash: bool,
    /// What fills bytes before EM, when EM is shorter.
    lead: u8,
}

impl Pss {
    fn new(hash: Hash, random: &mut Random) -> Pss {
        let salt = random.bytes(hash_of(hash, &[]).len());
        Pss {
            hash,
            mgf: hash,
            salt,
            hashed_salt: None,
            with_zeros: true,
            separator: 0x01,
            trailer: 0xBC,
            bits_delta: 0,
            set_top_bit: false,
            poke: None,
            flip_hash: false,
            lead: 0x00,
        }
    }

    /// The `length`-byte block for a `bits`-bit modulus, if it fits.
    fn block(&self, bits: usize, length: usize, message_hash: &[u8]) -> Option<Vec<u8>> {
        let em_bits = bits.checked_add_signed(self.bits_delta - 1)?;
        let em_length = em_bits.div_ceil(8);
        let zeros: &[u8] = if self.with_zeros { &[0; PREFIX_ZEROS] } else { &[] };
        let hashed_salt = self.hashed_salt.as_ref().unwrap_or(&self.salt);
        let mut hashed = hash_of(self.hash, &[zeros, message_hash, hashed_salt]);
        let padding = em_length.checked_sub(self.salt.len() + hashed.len() + 2)?;
        let mut masked = [&vec![0; padding][..], &[self.separator], &self.salt].concat();
        if let Some(at) = self.poke {
            masked[at.min(padding.checked_sub(1)?)] = 0x01;
        }
        mgf1(self.mgf, &hashed, &mut masked);
        let top_bits = 8 * em_length - em_bits;
        masked[0] &= 0xFF >> top_bits;
        if self.set_top_bit {
            masked[0] |= 0x80 >> top_bits.checked_sub(1)?;
        }
        if self.flip_hash {
            hashed[3] ^= 0x10;
        }
        let lead = vec![self.lead; length.checked_sub(em_length)?];
        Some([&lead[..], &masked, &hashed, &[self.trailer]].concat())
    }
}

/// A PSS signature over `message`, as TLS 1.3 asks.
pub fn signed(key: &PrimeKey, hash: Hash, message: &[u8]) -> Vec<u8> {
    let pss = Pss::new(hash, &mut Random(0x77));
    key.raw(&pss.block(key.bits(), key.length(), &hash_of(hash, &[message])).unwrap())
}

/// XORs MGF1 of `seed` onto `target`, by RFC 8017 B.2.1.
fn mgf1(hash: Hash, seed: &[u8], target: &mut [u8]) {
    let stream = (0_u32..).flat_map(|counter| hash_of(hash, &[seed, &counter.to_be_bytes()]));
    target.iter_mut().zip(stream).for_each(|(byte, mask)| *byte ^= mask);
}

fn check(key: &PrimeKey, hash: Hash, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
    verifier(Algorithm::Rsa).verify(&key.public(), Scheme::RsaPss(hash), message, signature)
}

/// Every encoding that differs from `good` by one choice, named.
fn malformed(good: &Pss, random: &mut Random, bits: usize) -> Vec<(String, Pss)> {
    let hash_length = good.salt.len();
    let em_length = (bits - 1).div_ceil(8);
    let mut changed: Vec<(String, Pss)> = Vec::new();
    let mut with = |name: String, change: &dyn Fn(&mut Pss)| {
        let mut pss = good.clone();
        change(&mut pss);
        changed.push((name, pss));
    };
    for salt_length in [0, 1, hash_length - 1, hash_length + 1, 2 * hash_length, em_length - hash_length - 2] {
        let salt = random.bytes(salt_length);
        with(format!("salt of {salt_length} bytes"), &|pss| pss.salt.clone_from(&salt));
    }
    for trailer in [0xBB, 0xBD, 0x00, 0xCC, 0x3C] {
        with(format!("trailer {trailer:02x}"), &|pss| pss.trailer = trailer);
    }
    for separator in [0x00, 0x02, 0x81, 0xFF] {
        with(format!("separator {separator:02x}"), &|pss| pss.separator = separator);
    }
    for at in [0, 1, 50, usize::MAX] {
        with(format!("padding byte {at} not zero"), &|pss| pss.poke = Some(at));
    }
    for mgf in HASHES.into_iter().filter(|mgf| *mgf != good.hash) {
        with(format!("MGF1 over {mgf:?}"), &|pss| pss.mgf = mgf);
    }
    let other_salt = random.bytes(hash_length);
    with("H over another salt".into(), &|pss| pss.hashed_salt = Some(other_salt.clone()));
    with("M' without its zeros".into(), &|pss| pss.with_zeros = false);
    with("lowest must-be-zero bit of masked DB set".into(), &|pss| pss.set_top_bit = true);
    with("a flipped bit in H".into(), &|pss| pss.flip_hash = true);
    with("emBits = modBits".into(), &|pss| pss.bits_delta = 1);
    with("emBits = modBits - 2".into(), &|pss| pss.bits_delta = -1);
    with("leading byte 01".into(), &|pss| pss.lead = 0x01);
    changed
}

#[test]
fn pss_signatures_pass_at_every_size_and_hash() {
    let mut random = Random(0x5A17_5A17_5A17_5A17);
    for (at, bits) in SIZES.into_iter().enumerate() {
        for (round, hash) in HASHES.into_iter().enumerate() {
            let exponent = EXPONENTS[(at + round) % EXPONENTS.len()];
            let key = PrimeKey::new(bits, exponent);
            let block = Pss::new(hash, &mut random).block(bits, key.length(), &hash_of(hash, &[MESSAGE])).unwrap();
            let signature = key.raw(&block);
            assert_eq!(check(&key, hash, MESSAGE, &signature), Ok(()), "{bits} bits, {hash:?}");
            for other in HASHES.into_iter().filter(|other| *other != hash) {
                assert_eq!(check(&key, other, MESSAGE, &signature), Err(Refusal::BadSignature), "{bits} as {other:?}");
            }
            let pkcs1 = verifier(Algorithm::Rsa).verify(&key.public(), Scheme::RsaPkcs1(hash), MESSAGE, &signature);
            assert_eq!(pkcs1, Err(Refusal::BadSignature), "{bits} bits, {hash:?} as PKCS1-v1_5");
        }
    }
}

/// Signs each malformed encoding at `bits` that can be signed.
fn refuse_malformed(bits: usize, hashes: &[Hash], random: &mut Random) {
    let key = PrimeKey::new(bits, 65_537);
    for hash in hashes {
        let message_hash = hash_of(*hash, &[MESSAGE]);
        let good = Pss::new(*hash, random);
        let right = good.block(bits, key.length(), &message_hash).unwrap();
        for (name, pss) in malformed(&good, random, bits) {
            let block = pss.block(bits, key.length(), &message_hash).filter(|block| *block != right);
            let Some(signature) = block.and_then(|block| key.try_raw(&block)) else {
                assert!(MAY_NOT_EXIST.contains(&name.as_str()), "{bits} {hash:?}: {name} not signed");
                continue;
            };
            assert_eq!(check(&key, *hash, MESSAGE, &signature), Err(Refusal::BadSignature), "{bits} {hash:?}: {name}");
        }
    }
}

#[test]
fn malformed_pss_encodings_are_refused_at_2048_and_2049_bits() {
    let mut random = Random(0x0BAD_0BAD_0BAD_0001);
    for bits in [2048, 2049] {
        refuse_malformed(bits, &HASHES, &mut random);
    }
}

#[test]
fn malformed_pss_encodings_are_refused_at_2050_and_2055_bits() {
    let mut random = Random(0x0BAD_0BAD_0BAD_0002);
    for bits in [2050, 2055] {
        refuse_malformed(bits, &HASHES, &mut random);
    }
}

/// Wider moduli take one hash each, in turn.
#[test]
fn malformed_pss_encodings_are_refused_at_3073_and_4089_bits() {
    let mut random = Random(0x0BAD_0BAD_0BAD_0003);
    refuse_malformed(3073, &[Hash::Sha256], &mut random);
    refuse_malformed(4089, &[Hash::Sha384], &mut random);
}

#[test]
fn malformed_pss_encodings_are_refused_at_4095_and_4096_bits() {
    let mut random = Random(0x0BAD_0BAD_0BAD_0004);
    refuse_malformed(4095, &[Hash::Sha512], &mut random);
    refuse_malformed(4096, &[Hash::Sha256], &mut random);
}
