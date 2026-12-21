//! Powers modulo an odd modulus, by Montgomery, at fixed widths.

use crypto_bigint::modular::montgomery_reduction;
use crypto_bigint::{Limb, U2048, U3072, U4096, Uint, Word};

use super::refusal::{MALFORMED, Refusal};

/// The longest modulus taken, in bytes.
pub(super) const MODULUS_BYTES_MAX: usize = U4096::BYTES;
const WORD_BYTES: usize = size_of::<Word>();
const BYTE_BITS: u32 = 8;

/// `base` to `exponent` modulo `modulus`, big-endian, into `result`.
#[optimize(size)]
pub(super) fn power(modulus: &[u8], exponent: u32, base: &[u8], result: &mut [u8]) -> Result<(), Refusal> {
    let length = modulus.len();
    let is_odd = modulus.last().is_some_and(|last| last & 1 == 1);
    // Equal lengths, so byte order is number order.
    let is_below = base.len() == length && base < modulus;
    if !is_odd || !is_below || result.len() != length || exponent == 0 {
        return Err(MALFORMED);
    }
    if length <= U2048::BYTES {
        power_at::<{ U2048::LIMBS }>(modulus, exponent, base, result)
    } else if length <= U3072::BYTES {
        power_at::<{ U3072::LIMBS }>(modulus, exponent, base, result)
    } else if length <= U4096::BYTES {
        power_at::<{ U4096::LIMBS }>(modulus, exponent, base, result)
    } else {
        Err(MALFORMED)
    }
}

/// The power at one width, which holds the modulus.
#[optimize(size)]
fn power_at<const LIMBS: usize>(modulus: &[u8], exponent: u32, base: &[u8], result: &mut [u8]) -> Result<(), Refusal> {
    let arithmetic = Montgomery::new(read::<LIMBS>(modulus).ok_or(MALFORMED)?);
    let base = read::<LIMBS>(base).ok_or(MALFORMED)?;
    let in_form = arithmetic.multiply(&base, &arithmetic.r_squared());
    let raised = arithmetic.raise(&in_form, exponent as usize);
    write(&arithmetic.reduce(&raised), result);
    Ok(())
}

/// Montgomery products modulo one odd modulus, with R the width.
struct Montgomery<const LIMBS: usize> {
    modulus: Uint<LIMBS>,
    /// Minus the modulus's inverse, modulo one word.
    inverse: Limb,
}

impl<const LIMBS: usize> Montgomery<LIMBS> {
    #[optimize(size)]
    fn new(modulus: Uint<LIMBS>) -> Montgomery<LIMBS> {
        let lowest = modulus.as_words().first().copied().unwrap_or(1);
        let inverse = Uint::<1>::from_word(lowest).inv_mod2k_vartime(Limb::BITS).as_words()[0];
        Montgomery { modulus, inverse: Limb(inverse.wrapping_neg()) }
    }

    /// `left` times `right` over R, both below the modulus.
    #[optimize(size)]
    fn multiply(&self, left: &Uint<LIMBS>, right: &Uint<LIMBS>) -> Uint<LIMBS> {
        montgomery_reduction(&left.mul_wide(right), &self.modulus, self.inverse)
    }

    #[optimize(size)]
    fn square(&self, value: &Uint<LIMBS>) -> Uint<LIMBS> {
        montgomery_reduction(&value.square_wide(), &self.modulus, self.inverse)
    }

    /// `value` over R: out of Montgomery form.
    #[optimize(size)]
    fn reduce(&self, value: &Uint<LIMBS>) -> Uint<LIMBS> {
        montgomery_reduction(&(*value, Uint::ZERO), &self.modulus, self.inverse)
    }

    /// R modulo the modulus: one in Montgomery form.
    #[optimize(size)]
    fn one(&self) -> Uint<LIMBS> {
        let bits = self.modulus.bits_vartime();
        // 2^bits less the modulus, already below the modulus.
        let start = Uint::ONE.shl_vartime(bits).wrapping_sub(&self.modulus);
        (bits..Uint::<LIMBS>::BITS).fold(start, |value, _| value.add_mod(&value, &self.modulus))
    }

    /// R² modulo the modulus: Montgomery two raised to R.
    #[optimize(size)]
    fn r_squared(&self) -> Uint<LIMBS> {
        let one = self.one();
        self.raise(&one.add_mod(&one, &self.modulus), Uint::<LIMBS>::BITS)
    }

    /// `base`, in Montgomery form, to `exponent`, from the top bit.
    #[optimize(size)]
    fn raise(&self, base: &Uint<LIMBS>, exponent: usize) -> Uint<LIMBS> {
        let below_top = usize::BITS.saturating_sub(exponent.leading_zeros() + 1);
        // Keys and signatures are public: no step needs constant time.
        (0..below_top).rev().fold(*base, |value, bit| {
            let squared = self.square(&value);
            if exponent >> bit & 1 == 1 { self.multiply(&squared, base) } else { squared }
        })
    }
}

/// The big-endian `bytes` as a number, if it fits.
#[optimize(size)]
fn read<const LIMBS: usize>(bytes: &[u8]) -> Option<Uint<LIMBS>> {
    if bytes.len() > Uint::<LIMBS>::BYTES {
        return None;
    }
    let mut words: [Word; LIMBS] = [0; LIMBS];
    words.iter_mut().zip(bytes.rchunks(WORD_BYTES)).for_each(|(word, chunk)| {
        *word = chunk.iter().fold(0, |value, byte| value << BYTE_BITS | Word::from(*byte));
    });
    Some(Uint::from_words(words))
}

/// `value` big-endian into all of `bytes`; it must fit.
#[optimize(size)]
fn write<const LIMBS: usize>(value: &Uint<LIMBS>, bytes: &mut [u8]) {
    bytes.rchunks_mut(WORD_BYTES).zip(value.as_words()).for_each(|(chunk, word)| {
        chunk.iter_mut().rev().zip(word.to_be_bytes().iter().rev()).for_each(|(byte, digit)| *byte = *digit);
    });
}
