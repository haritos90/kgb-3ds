//! Modular powers against the big-number package's own, slower ones.

use std::ops::Range;

use crypto_bigint::{Limb, U4096};

use super::power::{MODULUS_BYTES_MAX, power};
use super::prime::{digits, number, reference, references};
use super::*;

/// Modulus sizes in bits: each width, its edges, and between.
const MODULUS_BITS: [usize; 11] = [2048, 2049, 2111, 2560, 3071, 3072, 3073, 3500, 4094, 4095, 4096];
const EXPONENTS: [u32; 4] = [3, 17, 65_537, 0x1_FFFF];
/// Exponents with and without zero bits under the top.
const SWEPT_EXPONENTS: [u32; 10] = [3, 5, 9, 17, 65_537, 0x1_0003, 0x1_8001, 43_147, 0x1_FFFF, 0x1_5555];
/// Random moduli at each width and edge.
const EDGE_BITS: [usize; 9] = [2048, 2049, 2112, 3008, 3072, 3073, 4032, 4095, 4096];
/// Exponents the shift-and-add reference checks, being slow.
const SHIFTED_EXPONENTS: [u32; 3] = [3, 5, 9];
/// Rounds of the seeded run over inputs keys cannot give.
const POWER_ROUNDS: usize = 3_000;

/// What `power` answers, which must be a value.
fn raised(modulus: &[u8], exponent: u32, base: &[u8]) -> Vec<u8> {
    let mut result = vec![0xA5; modulus.len()];
    assert_eq!(power(modulus, exponent, base, &mut result), Ok(()), "{} bytes, e {exponent}", modulus.len());
    result
}

#[test]
fn powers_match_the_reference_at_every_width_and_edge() {
    let mut random = Random(0x0DDB_1A5E_5BAD_5EED);
    for (at, bits) in MODULUS_BITS.into_iter().enumerate() {
        let modulus = random.odd(bits);
        let mut base = random.odd(bits);
        base[0] >>= 1;
        let exponent = EXPONENTS[at % EXPONENTS.len()];
        let mut found = vec![0; modulus.len()];
        assert_eq!(power(&modulus, exponent, &base, &mut found), Ok(()), "{bits}");
        assert_eq!(found, reference(&modulus, &exponent.to_be_bytes(), &base), "{bits} bits, exponent {exponent}");
    }
}

#[test]
fn every_exponent_taken_matches_the_reference() {
    let mut random = Random(0x5EED_0FA1_17E5);
    let modulus = random.odd(2048);
    let base = [&[0x01][..], &random.odd(2040)].concat();
    for exponent in EXPONENTS.into_iter().chain([1, 5, 0x1_0001 + 2]) {
        let mut found = vec![0; modulus.len()];
        assert_eq!(power(&modulus, exponent, &base, &mut found), Ok(()));
        assert_eq!(found, reference(&modulus, &exponent.to_be_bytes(), &base), "{exponent}");
    }
}

#[test]
fn small_and_edge_bases_raise_as_numbers_do() {
    let modulus = Random(7).odd(3072);
    let mut below = modulus.clone();
    *below.last_mut().unwrap() -= 1;
    let mut two = vec![0; modulus.len()];
    *two.last_mut().unwrap() = 2;
    let mut found = vec![0; modulus.len()];
    for base in [vec![0; modulus.len()], two.clone(), below.clone()] {
        assert_eq!(power(&modulus, 3, &base, &mut found), Ok(()));
        assert_eq!(found, reference(&modulus, &[3], &base));
    }
    assert_eq!(power(&modulus, 3, &two, &mut found), Ok(()));
    assert_eq!(found[found.len() - 1], 8);
    assert!(found[..found.len() - 1].iter().all(|byte| *byte == 0));
    assert_eq!(power(&modulus, 65_537, &below, &mut found), Ok(()));
    assert_eq!(found, below, "minus one to an odd power");
}

#[test]
fn inputs_outside_the_rules_refuse_without_arithmetic() {
    let modulus = Random(9).odd(2048);
    let base = vec![0x01; 256];
    let mut result = vec![0; 256];
    let mut even = modulus.clone();
    *even.last_mut().unwrap() ^= 1;
    assert_eq!(power(&even, 3, &base, &mut result), Err(MALFORMED));
    assert_eq!(power(&modulus, 3, &modulus, &mut result), Err(MALFORMED));
    assert_eq!(power(&modulus, 3, &vec![0xFF; 256], &mut result), Err(MALFORMED));
    assert_eq!(power(&modulus, 3, &base[1..], &mut result), Err(MALFORMED));
    assert_eq!(power(&modulus, 3, &base, &mut result[1..]), Err(MALFORMED));
    assert_eq!(power(&modulus, 0, &base, &mut result), Err(MALFORMED));
    assert_eq!(power(&[], 3, &[], &mut []), Err(MALFORMED));
    let wide = Random(11).odd(4104);
    let mut wide_result = vec![0; wide.len()];
    assert_eq!(power(&wide, 3, &vec![0x01; wide.len()], &mut wide_result), Err(MALFORMED));
}

/// Each bit length in `bits`, a random modulus and base.
fn sweep(bits: Range<usize>, seed: u64) {
    let mut random = Random(seed);
    for bits in bits {
        let modulus = random.odd(bits);
        let base = random.below_number(&modulus);
        let exponent = SWEPT_EXPONENTS[bits % SWEPT_EXPONENTS.len()];
        let found = raised(&modulus, exponent, &base);
        assert_eq!(found, reference(&modulus, &exponent.to_be_bytes(), &base), "{bits} bits, exponent {exponent}");
    }
}

#[test]
fn powers_match_the_reference_at_every_bit_length_to_2559() {
    sweep(2048..2560, 0x1111_2222_3333_4444);
}

#[test]
fn powers_match_the_reference_at_every_bit_length_to_3071() {
    sweep(2560..3072, 0x5555_6666_7777_8888);
}

#[test]
fn powers_match_the_reference_at_every_bit_length_to_3583() {
    sweep(3072..3584, 0x9999_AAAA_BBBB_CCCC);
}

#[test]
fn powers_match_the_reference_at_every_bit_length_to_4096() {
    sweep(3584..4097, 0xDDDD_EEEE_FFFF_1234);
}

/// `2^power + add`, big-endian, with no leading zero.
fn two_to(power: usize, add: i8) -> Vec<u8> {
    let mut number = vec![0; power / 8 + 1];
    number[0] = 1 << (power % 8);
    let number = if add < 0 { minus(&number, add.unsigned_abs()) } else { plus(&number, add as u8) };
    number.iter().position(|byte| *byte != 0).map(|first| number[first..].to_vec()).unwrap()
}

fn plus(number: &[u8], small: u8) -> Vec<u8> {
    let mut number = number.to_vec();
    *number.last_mut().unwrap() += small;
    number
}

fn minus(number: &[u8], small: u8) -> Vec<u8> {
    let mut number = number.to_vec();
    let mut borrow = i16::from(small);
    for byte in number.iter_mut().rev() {
        let value = i16::from(*byte) - borrow;
        *byte = value.rem_euclid(256) as u8;
        borrow = i16::from(value < 0);
    }
    number
}

fn half(number: &[u8]) -> Vec<u8> {
    let mut carry = 0;
    let halve = |byte: &u8| {
        let value = (carry << 8 | u16::from(*byte)) >> 1;
        carry = u16::from(*byte & 1);
        value as u8
    };
    number.iter().map(halve).collect()
}

/// Odd primes from 3 multiplied, to `bits` or more.
fn small_factors(bits: usize) -> Vec<u8> {
    let is_prime = |candidate: u64| {
        (3..candidate)
            .step_by(2)
            .take_while(|factor| factor * factor <= candidate)
            .all(|factor| !candidate.is_multiple_of(factor))
    };
    let mut product = U4096::ONE;
    for candidate in (3_u64..).step_by(2).filter(|candidate| is_prime(*candidate)) {
        if product.bits_vartime() >= bits {
            break;
        }
        product = product.wrapping_mul(&U4096::from_u64(candidate));
    }
    digits(&product, product.bits_vartime().div_ceil(8))
}

/// `left + right` modulo `modulus`, both below it.
fn add_modulo(left: &U4096, right: &U4096, modulus: &U4096) -> U4096 {
    let (sum, carry) = left.adc(right, Limb::ZERO);
    if carry.0 != 0 || sum >= *modulus { sum.wrapping_sub(modulus) } else { sum }
}

/// `left * right` modulo `modulus` by doubling and adding.
fn multiply_modulo(left: &U4096, right: &U4096, modulus: &U4096) -> U4096 {
    (0..right.bits_vartime()).rev().fold(U4096::ZERO, |product, bit| {
        let doubled = add_modulo(&product, &product, modulus);
        if right.bit_vartime(bit) { add_modulo(&doubled, left, modulus) } else { doubled }
    })
}

/// `base` to `exponent` modulo `modulus`, with no Montgomery form.
fn shift_and_add(modulus: &[u8], exponent: u32, base: &[u8]) -> Vec<u8> {
    let (modulus_number, base) = (number::<{ U4096::LIMBS }>(modulus), number::<{ U4096::LIMBS }>(base));
    let one = if modulus_number == U4096::ONE { U4096::ZERO } else { U4096::ONE };
    let raised = (0..exponent.bit_width()).rev().fold(one, |value, bit| {
        let squared = multiply_modulo(&value, &value, &modulus_number);
        if exponent >> bit & 1 == 1 { multiply_modulo(&squared, &base, &modulus_number) } else { squared }
    });
    digits(&raised, modulus.len())
}

/// Moduli at widths and edges, 2^k±1, and smooth ones.
fn edge_moduli(random: &mut Random) -> Vec<Vec<u8>> {
    let mut moduli: Vec<Vec<u8>> = EDGE_BITS.iter().map(|bits| random.odd(*bits)).collect();
    let powers = [(2048, 1), (2048, -1), (3072, 1), (4095, 1), (4096, -1), (2047, 1)];
    moduli.extend(powers.map(|(power, add)| two_to(power, add)));
    moduli.extend([small_factors(2048), small_factors(4000)]);
    moduli
}

#[test]
fn powers_at_the_edges_match_both_references() {
    let mut random = Random(0xFEED_FACE_CAFE_BEEF);
    for modulus in edge_moduli(&mut random) {
        let length = modulus.len();
        let below_one = minus(&modulus, 1);
        let small = |value: &[u8]| [&vec![0; length - value.len()][..], value].concat();
        let bases = [
            small(&[]),
            small(&[1]),
            small(&[2]),
            small(&[1, 0]),
            minus(&modulus, 2),
            half(&below_one),
            random.below_number(&modulus),
            [&[0][..], &random.bytes(length - 1)].concat(),
            below_one,
        ];
        let exponents = SWEPT_EXPONENTS.map(u32::to_be_bytes);
        let pairs: Vec<(&[u8], &[u8])> =
            bases.iter().flat_map(|base| exponents.iter().map(move |exponent| (&exponent[..], &base[..]))).collect();
        let mut expected = references(&modulus, &pairs).into_iter();
        for (at, base) in bases.iter().enumerate() {
            for exponent in SWEPT_EXPONENTS {
                let found = raised(&modulus, exponent, base);
                assert_eq!(Some(found), expected.next(), "{length} bytes, base {at}, e {exponent}");
            }
            for exponent in SHIFTED_EXPONENTS {
                let found = raised(&modulus, exponent, base);
                assert_eq!(found, shift_and_add(&modulus, exponent, base), "{length} bytes, base {at}, e {exponent}");
            }
        }
        let base = random.below_number(&modulus);
        assert_eq!(raised(&modulus, 65_537, &base), shift_and_add(&modulus, 65_537, &base), "{length} bytes, 65537");
    }
}

/// Lengths around each width, for inputs a key cannot give.
const ANY_LENGTHS: [usize; 12] = [0, 1, 2, 31, 256, 257, 384, 385, 511, 512, 513, 600];

#[test]
fn power_never_panics_and_is_right_whenever_it_answers() {
    let mut random = Random(0x0123_4567_89AB_CDEF);
    for round in 0..POWER_ROUNDS {
        let length = ANY_LENGTHS[random.below(ANY_LENGTHS.len())];
        let mut modulus = random.bytes(length);
        if round % 3 == 0 && length > 2 {
            modulus[..length - 2].fill(0);
        }
        if let Some(last) = modulus.last_mut() {
            *last |= u8::from(round % 5 != 0);
        }
        let base_length = if round % 7 == 0 { random.below(length + 2) } else { length };
        let mut base = random.bytes(base_length);
        if base_length == length && length > 0 && round % 11 != 0 {
            base[0] &= modulus[0];
        }
        let result_length = if round % 13 == 0 { random.below(length + 2) } else { length };
        let exponent = [0, 1, 2, 3, 65_537, u32::MAX, random.next() as u32][random.below(7)];
        let mut result = vec![0; result_length];
        let answer = power(&modulus, exponent, &base, &mut result);
        let is_odd = modulus.last().is_some_and(|last| last & 1 == 1);
        let is_taken = (1..=MODULUS_BYTES_MAX).contains(&length)
            && is_odd
            && base.len() == length
            && base < modulus
            && result_length == length
            && exponent != 0;
        assert_eq!(answer.is_ok(), is_taken, "round {round}");
        let is_one = modulus.iter().rev().skip(1).all(|byte| *byte == 0) && modulus.last() == Some(&1);
        if is_taken && !is_one {
            assert_eq!(result, reference(&modulus, &exponent.to_be_bytes(), &base), "round {round}, e {exponent}");
        }
    }
}

/// Key reading forbids it; the arithmetic still answers zero.
#[test]
fn a_modulus_of_one_raises_to_zero() {
    let mut result = [0xA5];
    assert_eq!(power(&[1], 3, &[0], &mut result), Ok(()));
    assert_eq!(result, [0]);
}
