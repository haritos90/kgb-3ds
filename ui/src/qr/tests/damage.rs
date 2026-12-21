//! Modules flipped at random, within and beyond each block's correction.

use super::super::codewords::interleaved;
use super::*;

/// Rounds per test; a larger run sets the variable.
const ROUNDS_VARIABLE: &str = "QR_DAMAGE_ROUNDS";
const DEFAULT_ROUNDS: usize = 1200;
/// Versions drawn from; a larger run widens them.
const VERSIONS_VARIABLE: &str = "QR_DAMAGE_VERSIONS";
const DEFAULT_VERSIONS: usize = 12;

pub fn setting(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

#[derive(Debug, Default)]
struct Tally {
    rounds: usize,
    right: usize,
    refused: usize,
    unread: usize,
    wrong: usize,
}

impl Tally {
    fn count(&mut self, result: Result<String, Fault>, text: &str) {
        self.rounds += 1;
        match result {
            Ok(read) if read == text => self.right += 1,
            Ok(_) => self.wrong += 1,
            Err(Fault::Refused(_)) => self.refused += 1,
            Err(Fault::Unreadable) => self.unread += 1,
        }
    }
}

/// A random code and its text.
fn random_code(seeded: &mut Seeded, versions: usize) -> (QrCode, String, Level) {
    let version = 1 + seeded.below(versions.clamp(1, 40)) as u8;
    let level = LEVELS[seeded.below(4)];
    let bits = Blocks::of(version, level).data_codewords() * 8;
    let mode = [Mode::Digits, Mode::Letters, Mode::Bytes][seeded.below(3)];
    let length = 1 + seeded.below(capacity(mode, version, bits));
    let text = sample_text(mode, length, seeded.next());
    let code = make(&[segment(mode, &text)], version, level, seeded.below(8) as u8).expect("fits");
    (code, text, level)
}

/// Flips bits of `per_block[block]` distinct codewords in each block.
fn damage(modules: &mut Modules, blocks: Blocks, per_block: &[usize], seeded: &mut Seeded) {
    let mut functions = Modules::new();
    mark_functions(((modules.side() - 17) / 4) as u8, &mut functions);
    let places: Vec<(usize, usize)> = data_places(&functions).collect();
    for (block, errors) in per_block.iter().enumerate() {
        let length = blocks.data_in(block) + blocks.ecc;
        let mut chosen: Vec<usize> = (0..length).collect();
        (0..length).for_each(|at| chosen.swap(at, at + seeded.below(length - at)));
        for at in &chosen[..*errors] {
            let codeword = interleaved(blocks, block, *at);
            let flips = 1 + seeded.below(255);
            for bit in (0..8).filter(|bit| flips >> bit & 1 == 1) {
                let (x, y) = places[codeword * 8 + bit];
                modules.set(x, y, !modules.is_dark(x, y));
            }
        }
    }
}

fn run(beyond: bool, seed: u64) -> Tally {
    let mut seeded = Seeded(seed);
    let mut work = Work::new();
    let mut tally = Tally::default();
    let versions = setting(VERSIONS_VARIABLE, DEFAULT_VERSIONS);
    for _ in 0..setting(ROUNDS_VARIABLE, DEFAULT_ROUNDS) {
        let (code, text, level) = random_code(&mut seeded, versions);
        let version = code.version().value();
        let blocks = Blocks::of(version, level);
        let mut per_block: Vec<usize> = (0..blocks.count).map(|_| seeded.below(blocks.correctable + 1)).collect();
        if beyond {
            let over = seeded.below(blocks.count);
            per_block[over] = blocks.correctable + 1 + seeded.below(blocks.ecc - blocks.correctable);
        }
        let mut modules = modules_of(&code);
        damage(&mut modules, blocks, &per_block, &mut seeded);
        let result = work
            .decode(&mut modules, version)
            .map(|found| String::from_utf8_lossy(&work.text[..found.length]).into_owned());
        tally.count(result, &text);
    }
    tally
}

#[test]
fn damage_within_correction_always_reads_right() {
    let tally = run(false, 11);
    println!("within: {tally:?}");
    assert_eq!(tally.right, tally.rounds, "{tally:?}");
}

#[test]
fn damage_beyond_correction_never_reads_wrong() {
    let tally = run(true, 12);
    println!("beyond: {tally:?}");
    assert_eq!(tally.wrong, 0, "{tally:?}");
}

#[test]
fn flips_anywhere_never_read_wrong() {
    let mut seeded = Seeded(13);
    let mut work = Work::new();
    let mut tally = Tally::default();
    let versions = setting(VERSIONS_VARIABLE, DEFAULT_VERSIONS);
    for _ in 0..setting(ROUNDS_VARIABLE, DEFAULT_ROUNDS) {
        let (code, text, _) = random_code(&mut seeded, versions);
        let mut modules = modules_of(&code);
        let side = modules.side();
        let flips = 1 + seeded.below(side * side * 3 / 10);
        for _ in 0..flips {
            let (x, y) = (seeded.below(side), seeded.below(side));
            modules.set(x, y, !modules.is_dark(x, y));
        }
        let result = work
            .decode(&mut modules, code.version().value())
            .map(|found| String::from_utf8_lossy(&work.text[..found.length]).into_owned());
        tally.count(result, &text);
    }
    println!("anywhere: {tally:?}");
    assert_eq!(tally.wrong, 0, "{tally:?}");
}
