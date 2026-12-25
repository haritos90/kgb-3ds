//! Montgomery arithmetic modulo one 384-bit prime, as loops over its words.
//!
//! Not in the published 0.13.1, which takes these functions from fiat-crypto
//! with every step written out. Constant time, as those are.

use elliptic_curve::bigint::{WideWord, Word, U384};

/// The functions the field macros name, modulo `$prime`.
macro_rules! functions {
    ($prime:expr) => {
        const PRIME: Prime = Prime::new(&$prime);

        const fn from_montgomery(value: &Words) -> Words {
            PRIME.leave(value)
        }

        const fn to_montgomery(value: &Words) -> Words {
            PRIME.enter(value)
        }

        const fn add(left: &Words, right: &Words) -> Words {
            PRIME.add(left, right)
        }

        const fn subtract(left: &Words, right: &Words) -> Words {
            PRIME.subtract(left, right)
        }

        const fn multiply(left: &Words, right: &Words) -> Words {
            PRIME.multiply(left, right)
        }

        const fn negate(value: &Words) -> Words {
            PRIME.subtract(&[0; U384::LIMBS], value)
        }

        const fn square(value: &Words) -> Words {
            PRIME.multiply(value, value)
        }
    };
}
pub(super) use functions;

const WORDS: usize = U384::LIMBS;

/// A number's words, the lowest first.
pub(super) type Words = [Word; WORDS];

/// A prime of 384 bits and what products modulo it need; R is 2^384.
pub(super) struct Prime {
    words: Words,
    /// Minus the prime's inverse modulo one word.
    inverse: Word,
    /// R² modulo the prime.
    r_squared: Words,
}

/// `left` + `right` + `carry`, and the carry out.
const fn add_word(left: Word, right: Word, carry: Word) -> (Word, Word) {
    let sum = left as WideWord + right as WideWord + carry as WideWord;
    (sum as Word, (sum >> Word::BITS) as Word)
}

/// `left` - `right` - `borrow`, and the borrow out, 0 or 1.
const fn subtract_word(left: Word, right: Word, borrow: Word) -> (Word, Word) {
    let difference = (left as WideWord).wrapping_sub(right as WideWord).wrapping_sub(borrow as WideWord);
    (difference as Word, (difference >> Word::BITS) as Word & 1)
}

/// `left` * `right` + `more` + `carry`, which two words always hold.
const fn multiply_word(left: Word, right: Word, more: Word, carry: Word) -> (Word, Word) {
    let sum = left as WideWord * right as WideWord + more as WideWord + carry as WideWord;
    (sum as Word, (sum >> Word::BITS) as Word)
}

/// `left` - `right`, and all ones where that went below zero, else 0.
const fn subtract_words(left: &Words, right: &Words) -> (Words, Word) {
    let mut difference = [0; WORDS];
    let mut borrow = 0;
    let mut at = 0;
    while at < WORDS {
        (difference[at], borrow) = subtract_word(left[at], right[at], borrow);
        at += 1;
    }
    (difference, borrow.wrapping_neg())
}

impl Prime {
    pub const fn new(prime: &U384) -> Prime {
        let words = *prime.as_words();
        // Each round doubles the low bits that are right, from three.
        let mut inverse = words[0];
        let mut round = 0;
        while round < 5 {
            inverse = inverse.wrapping_mul((2 as Word).wrapping_sub(words[0].wrapping_mul(inverse)));
            round += 1;
        }
        let unscaled = Prime { words, inverse: inverse.wrapping_neg(), r_squared: [0; WORDS] };
        // R modulo the prime, doubled into R².
        let mut r_squared = unscaled.reduce_once(&[0; WORDS], 1);
        let mut bit = 0;
        while bit < U384::BITS {
            r_squared = unscaled.add(&r_squared, &r_squared);
            bit += 1;
        }
        Prime { r_squared, ..unscaled }
    }

    /// `value`, with `above` as its next word, less the prime unless below it.
    const fn reduce_once(&self, value: &Words, above: Word) -> Words {
        let (mut reduced, below) = subtract_words(value, &self.words);
        // A word above pays for what the subtraction borrowed.
        let keep = below.wrapping_add(above);
        let mut at = 0;
        while at < WORDS {
            reduced[at] = value[at] & keep | reduced[at] & !keep;
            at += 1;
        }
        reduced
    }

    pub const fn add(&self, left: &Words, right: &Words) -> Words {
        let mut sum = [0; WORDS];
        let mut carry = 0;
        let mut at = 0;
        while at < WORDS {
            (sum[at], carry) = add_word(left[at], right[at], carry);
            at += 1;
        }
        self.reduce_once(&sum, carry)
    }

    pub const fn subtract(&self, left: &Words, right: &Words) -> Words {
        let (mut difference, below) = subtract_words(left, right);
        let mut carry = 0;
        let mut at = 0;
        while at < WORDS {
            (difference[at], carry) = add_word(difference[at], self.words[at] & below, carry);
            at += 1;
        }
        difference
    }

    /// `left` * `right` / R; one of them must be below the prime.
    pub const fn multiply(&self, left: &Words, right: &Words) -> Words {
        let mut product = [0; WORDS];
        let mut above = 0;
        let mut row = 0;
        while row < WORDS {
            let (lowest, mut carry) = multiply_word(left[row], right[0], product[0], 0);
            // This multiple of the prime clears the lowest word.
            let multiple = lowest.wrapping_mul(self.inverse);
            let (_, mut cleared) = multiply_word(multiple, self.words[0], lowest, 0);
            let mut at = 1;
            while at < WORDS {
                let word;
                (word, carry) = multiply_word(left[row], right[at], product[at], carry);
                (product[at - 1], cleared) = multiply_word(multiple, self.words[at], word, cleared);
                at += 1;
            }
            (product[WORDS - 1], above) = add_word(carry, cleared, above);
            row += 1;
        }
        self.reduce_once(&product, above)
    }

    /// `value`, of any size, in Montgomery form.
    pub const fn enter(&self, value: &Words) -> Words {
        self.multiply(value, &self.r_squared)
    }

    /// `value` out of Montgomery form.
    pub const fn leave(&self, value: &Words) -> Words {
        let mut one = [0; WORDS];
        one[0] = 1;
        self.multiply(value, &one)
    }
}

#[cfg(test)]
mod tests {
    use super::{Prime, Words, U384};
    use crate::{arithmetic::field, NistP384};
    use elliptic_curve::{
        bigint::modular::runtime_mod::{DynResidue, DynResidueParams},
        Curve,
    };

    const PRIMES: [U384; 2] = [field::MODULUS, NistP384::ORDER];
    const ROUNDS: usize = 2_000;

    /// Numbers at the edges of words, of the primes and of their halves.
    fn edges(prime: &U384) -> [U384; 9] {
        let largest = prime.wrapping_sub(&U384::ONE);
        let top = U384::ONE.shl_vartime(U384::BITS - 1);
        [
            U384::ZERO,
            U384::ONE,
            U384::from_u64(u64::MAX),
            U384::from_u64(u64::MAX).shl_vartime(64),
            largest,
            largest.wrapping_sub(&U384::ONE),
            largest.shr_vartime(1),
            top,
            top.wrapping_sub(&U384::ONE),
        ]
    }

    /// Numbers below `prime` without a pattern, the same in every run.
    fn scattered(prime: &U384) -> impl Iterator<Item = U384> + '_ {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        core::iter::repeat_with(move || (0..6).fold(U384::ZERO, |value, _| value.shl_vartime(64) | U384::from_u64(next())))
            .filter(move |value| value < prime)
    }

    /// Checks every operation on the pair against the plain library's.
    fn check(prime: &U384, left: &U384, right: &U384) {
        let ours = Prime::new(prime);
        let params = DynResidueParams::new(prime);
        let residue = |value: &U384| DynResidue::new(value, params);
        let leave = |value: &Words| U384::from_words(ours.leave(value));
        let (a, b) = (ours.enter(left.as_words()), ours.enter(right.as_words()));

        assert_eq!(leave(&a), *left);
        assert_eq!(leave(&ours.multiply(&a, &b)), residue(left).mul(&residue(right)).retrieve());
        assert_eq!(leave(&ours.add(&a, &b)), left.add_mod(right, prime));
        assert_eq!(leave(&ours.subtract(&a, &b)), left.sub_mod(right, prime));
        assert_eq!(leave(&ours.subtract(&[0; U384::LIMBS], &a)), left.neg_mod(prime));
        // Every result is the smallest that stands for it.
        for result in [ours.multiply(&a, &b), ours.add(&a, &b), ours.subtract(&a, &b)] {
            assert!(U384::from_words(result) < *prime);
        }
    }

    #[test]
    fn operations_at_the_edges_match_the_plain_ones() {
        for prime in &PRIMES {
            let edges = edges(prime);
            edges.iter().for_each(|left| edges.iter().for_each(|right| check(prime, left, right)));
        }
    }

    #[test]
    fn operations_on_scattered_numbers_match_the_plain_ones() {
        for prime in &PRIMES {
            let pairs = scattered(prime).zip(scattered(prime).skip(1));
            pairs.take(ROUNDS).for_each(|(left, right)| check(prime, &left, &right));
        }
    }

    #[test]
    fn a_number_not_below_the_prime_enters_as_its_rest() {
        for prime in &PRIMES {
            let ours = Prime::new(prime);
            for beyond in [*prime, prime.wrapping_add(&U384::ONE), U384::MAX] {
                let entered = ours.leave(&ours.enter(beyond.as_words()));
                assert_eq!(U384::from_words(entered), beyond.wrapping_sub(prime));
            }
        }
    }
}
