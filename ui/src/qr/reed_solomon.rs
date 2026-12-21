//! Reed–Solomon correction over GF(256), with QR codes' generator.

/// The field's reducing polynomial, x^8+x^4+x^3+x^2+1.
const FIELD_POLYNOMIAL: u16 = 0x11D;
/// Non-zero elements of the field.
const ORDER: usize = 255;
/// Correction codewords per block, at most.
pub const MAX_ECC: usize = 30;

struct Field {
    /// Generator powers, twice over so summed logs need no reduction.
    exp: [u8; 2 * ORDER],
    log: [u8; ORDER + 1],
}

const FIELD: Field = field();

const fn field() -> Field {
    let mut field = Field { exp: [0; 2 * ORDER], log: [0; ORDER + 1] };
    let mut value: u16 = 1;
    let mut power = 0;
    while power < ORDER {
        field.exp[power] = value as u8;
        field.exp[power + ORDER] = value as u8;
        field.log[value as usize] = power as u8;
        value <<= 1;
        if value > 0xFF {
            value ^= FIELD_POLYNOMIAL;
        }
        power += 1;
    }
    field
}

fn mul(left: u8, right: u8) -> u8 {
    if left == 0 || right == 0 {
        return 0;
    }
    FIELD.exp[usize::from(FIELD.log[usize::from(left)]) + usize::from(FIELD.log[usize::from(right)])]
}

/// `left / right`; `right` is never zero here.
fn div(left: u8, right: u8) -> u8 {
    if left == 0 || right == 0 {
        return 0;
    }
    let power = usize::from(FIELD.log[usize::from(left)]) + ORDER - usize::from(FIELD.log[usize::from(right)]);
    FIELD.exp[power % ORDER]
}

/// The generator to the power `power`.
fn alpha(power: usize) -> u8 {
    FIELD.exp[power % ORDER]
}

/// A polynomial with coefficients from the constant term up.
fn evaluate(coefficients: &[u8], at: u8) -> u8 {
    coefficients.iter().rev().fold(0, |sum, coefficient| mul(sum, at) ^ coefficient)
}

/// The received block evaluated at the generator's first `ecc` powers.
fn syndromes(block: &[u8], ecc: usize) -> [u8; MAX_ECC] {
    let mut found = [0; MAX_ECC];
    found.iter_mut().take(ecc).enumerate().for_each(|(power, syndrome)| {
        let root = alpha(power);
        *syndrome = block.iter().fold(0, |sum, byte| mul(sum, root) ^ byte);
    });
    found
}

/// Berlekamp–Massey: the error locator and its degree.
fn locator(syndromes: &[u8]) -> ([u8; MAX_ECC + 1], usize) {
    let mut current = [0u8; MAX_ECC + 1];
    let mut previous = [0u8; MAX_ECC + 1];
    current[0] = 1;
    previous[0] = 1;
    let (mut degree, mut shift, mut last_discrepancy) = (0, 1, 1);
    for step in 0..syndromes.len() {
        let known = current[1..=degree].iter().zip(syndromes[..step].iter().rev());
        let discrepancy = known.fold(syndromes[step], |sum, (term, syndrome)| sum ^ mul(*term, *syndrome));
        if discrepancy == 0 {
            shift += 1;
            continue;
        }
        let scale = div(discrepancy, last_discrepancy);
        let saved = current;
        current.iter_mut().skip(shift).zip(previous.iter()).for_each(|(term, old)| *term ^= mul(scale, *old));
        if 2 * degree <= step {
            degree = step + 1 - degree;
            previous = saved;
            last_discrepancy = discrepancy;
            shift = 1;
        } else {
            shift += 1;
        }
    }
    (current, degree)
}

/// The formal derivative, which in GF(2^8) keeps the odd terms.
fn derivative(polynomial: &[u8]) -> [u8; MAX_ECC] {
    let mut found = [0; MAX_ECC];
    found.iter_mut().zip(polynomial.iter().skip(1)).enumerate().for_each(|(power, (term, coefficient))| {
        if power % 2 == 0 {
            *term = *coefficient;
        }
    });
    found
}

/// Fixes `block`, last `ecc` bytes correction; gives errors fixed.
pub fn correct(block: &mut [u8], ecc: usize, most: usize) -> Option<usize> {
    let length = block.len();
    if ecc == 0 || ecc > MAX_ECC || ecc > length || length > ORDER {
        return None;
    }
    let syndromes = syndromes(block, ecc);
    if syndromes.iter().all(|syndrome| *syndrome == 0) {
        return Some(0);
    }
    let (locator, degree) = locator(&syndromes[..ecc]);
    if degree > most || degree == 0 {
        return None;
    }
    let locator = &locator[..=degree];
    // Omega = S(x) * Lambda(x) mod x^ecc.
    let mut omega = [0u8; MAX_ECC];
    omega.iter_mut().take(ecc).enumerate().for_each(|(power, term)| {
        let pairs = (0..=power.min(degree)).map(|at| mul(locator[at], syndromes[power - at]));
        *term = pairs.fold(0, |sum, product| sum ^ product);
    });
    let slope = derivative(locator);
    let mut found = 0;
    for position in 0..length {
        let inverse = alpha(ORDER - position % ORDER);
        if evaluate(locator, inverse) != 0 {
            continue;
        }
        let denominator = evaluate(&slope[..degree], inverse);
        let magnitude = mul(alpha(position), div(evaluate(&omega[..ecc], inverse), denominator));
        if denominator == 0 || magnitude == 0 {
            return None;
        }
        block[length - 1 - position] ^= magnitude;
        found += 1;
    }
    let settled = self::syndromes(block, ecc).iter().all(|syndrome| *syndrome == 0);
    (found == degree && settled).then_some(found)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Appends `ecc` correction codewords to `data`.
    pub fn encode(data: &[u8], ecc: usize) -> Vec<u8> {
        let mut generator = vec![1u8];
        for power in 0..ecc {
            let mut next = vec![0u8; generator.len() + 1];
            for (at, coefficient) in generator.iter().enumerate() {
                next[at] ^= coefficient;
                next[at + 1] ^= mul(*coefficient, alpha(power));
            }
            generator = next;
        }
        let mut remainder = vec![0u8; ecc];
        for byte in data {
            let factor = byte ^ remainder[0];
            remainder.rotate_left(1);
            remainder[ecc - 1] = 0;
            remainder
                .iter_mut()
                .zip(&generator[1..])
                .for_each(|(term, coefficient)| *term ^= mul(factor, *coefficient));
        }
        [data, &remainder].concat()
    }

    /// A small fixed-seed generator for the tests.
    pub struct Seeded(pub u64);

    impl Seeded {
        pub fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut mixed = self.0;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            mixed ^ (mixed >> 31)
        }

        pub fn below(&mut self, bound: usize) -> usize {
            (self.next() % bound as u64) as usize
        }
    }

    #[test]
    fn the_field_inverts_and_multiplies() {
        (1..=255u8).for_each(|value| assert_eq!(mul(value, div(1, value)), 1));
        assert_eq!(mul(0x80, 2), 0x1D);
    }

    #[test]
    fn corrects_up_to_its_limit_and_refuses_beyond() {
        use super::super::Level;
        use super::super::tables::Blocks;
        let levels = [Level::Low, Level::Medium, Level::Quartile, Level::High];
        let mut seeded = Seeded(7);
        let mut wrong = 0;
        for round in 0..2000 {
            let blocks = Blocks::of(1 + seeded.below(40) as u8, levels[seeded.below(4)]);
            let (ecc, most) = (blocks.ecc, blocks.correctable);
            let data: Vec<u8> = (0..blocks.short_data).map(|_| seeded.next() as u8).collect();
            let clean = encode(&data, ecc);
            let mut block = clean.clone();
            let errors = if round % 2 == 0 { seeded.below(most + 1) } else { most + 1 + seeded.below(ecc) };
            for _ in 0..errors {
                let at = seeded.below(block.len());
                block[at] ^= 1 + seeded.below(255) as u8;
            }
            let damaged = block.iter().zip(&clean).filter(|(now, was)| now != was).count();
            let result = correct(&mut block, ecc, most);
            if damaged <= most {
                assert_eq!(result, Some(damaged), "round {round}");
                assert_eq!(block, clean);
            } else if result.is_some() {
                wrong += usize::from(block != clean);
            }
        }
        assert_eq!(wrong, 0);
    }
}
