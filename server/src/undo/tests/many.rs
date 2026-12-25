//! Jobs of many files beside packages, in seeded orders.

use super::packages::Package;
use super::room::{bring, free, left, small};
use super::storm::Dice;
use super::*;
use crate::host::Making;

/// A job that writes its files one after another.
struct Many {
    room: Arc<Room<'static>>,
    name: String,
    sizes: Vec<u64>,
    /// Files that are whole.
    at: usize,
    /// Bytes of the open file.
    done: u64,
    file: Option<Box<dyn FileWrite>>,
}

impl Many {
    fn path(&self) -> String {
        format!("{}{}", self.name, self.at)
    }

    /// Bytes to come that no file on the card holds.
    fn owed(&self, card: &Card) -> u64 {
        let rest: u64 = self.sizes[self.at..].iter().map(|size| card.whole(*size)).sum();
        let held = if self.file.is_some() { card.stat(&self.path()).unwrap().size } else { 0 };
        rest - card.whole(held.max(self.done))
    }

    /// Brings the next bytes; whether the last file is whole.
    fn step(&mut self, card: &Card, bytes: u64) -> io::Result<bool> {
        let Some(size) = self.sizes.get(self.at).copied() else { return Ok(true) };
        let path = self.path();
        let file = match &mut self.file {
            Some(file) => file,
            None => self.file.insert(self.room.file(card, &path, 0, size)?),
        };
        let bytes = bytes.min(size - self.done);
        bring(file.as_mut(), bytes, 128 << 10)?;
        self.done += bytes;
        if self.done == size {
            (self.file, self.done, self.at) = (None, 0, self.at + 1);
        }
        Ok(self.at == self.sizes.len())
    }
}

/// Sizes of up to `count` files, each below `most`.
fn sizes(dice: &mut Dice, count: u64, most: u64) -> Vec<u64> {
    (0..=dice.roll(count)).map(|_| 1 + dice.roll(most)).collect()
}

/// Removes the files whose names begin with `name`.
fn clear(card: &Card, name: &str) {
    for entry in std::fs::read_dir(&card.root).unwrap().map(Result::unwrap) {
        if entry.file_name().to_string_lossy().starts_with(name.trim_start_matches('/')) {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
}

/// Runs jobs in the order of `seed`; all find room.
fn run(seed: u64, cluster: u64) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let kept = usize::try_from(dice.roll(7)).unwrap();
    let name = format!("many-{seed}-{cluster}");
    let (mut card, state) = small(&name, 100 * MB, kept, 9 * MB + seed % 5 * (70 << 10));
    card.cluster = Some(cluster);
    let card = Arc::new(card);
    let shared = card.clone() as Arc<dyn Fs>;
    let mut jobs: Vec<Many> = Vec::new();
    let mut package: Option<(Package, u64, String)> = None;
    for step in 0..150 {
        let told = format!("seed {seed}, step {step}, clusters of {cluster}");
        match dice.roll(12) {
            0 | 1 if jobs.len() < 4 => {
                // Some have many tiny files, some a few large ones.
                let sizes = if dice.roll(2) == 0 { sizes(&mut dice, 60, 9000) } else { sizes(&mut dice, 6, 9 * MB) };
                let total = sizes.iter().map(|size| card.whole(*size)).sum();
                if let Ok(room) = Room::shared(&shared, &state, total, 0, Takes::Later) {
                    jobs.push(Many { room, name: format!("/many-{step}."), sizes, at: 0, done: 0, file: None });
                }
            }
            2 if package.is_none() => {
                let (sizes, name) = (sizes(&mut dice, 4, 12 * MB), format!("/package-{step}."));
                let making = Making::ALL[usize::try_from(dice.roll(3)).unwrap()];
                let begun = Package::begin(&card, &state, &name, &sizes, making).ok();
                package = begun.map(|begun| (begun, sizes.iter().sum(), name));
            }
            3 if !jobs.is_empty() => {
                // Cancelled: its open file goes, its whole ones stay.
                let at = usize::try_from(dice.roll(jobs.len() as u64)).unwrap();
                let Many { file, name, at, .. } = jobs.swap_remove(at);
                if file.is_some() {
                    drop(file);
                    card.remove_file(&format!("{name}{at}")).unwrap();
                }
            }
            4 | 5 => {
                if let Some((mut running, rest, name)) = package.take() {
                    let bytes = (1 + dice.roll(8 * MB)).min(rest);
                    running.bring(bytes).unwrap_or_else(|error| panic!("{told}: package {error}"));
                    if rest > bytes {
                        package = Some((running, rest - bytes, name));
                    } else {
                        running.sink.finish().unwrap();
                        clear(&card, &name);
                    }
                }
            }
            _ if !jobs.is_empty() => {
                let at = usize::try_from(dice.roll(jobs.len() as u64)).unwrap();
                let is_over = jobs[at].step(&card, 1 + dice.roll(6 * MB));
                if is_over.unwrap_or_else(|error| panic!("{told}: {error}, {} entries", left(&card, &state))) {
                    let job = jobs.swap_remove(at);
                    if dice.roll(3) > 0 {
                        clear(&card, &job.name);
                    }
                }
            }
            _ => {}
        }
        let owed: u64 = jobs.iter().map(|job| job.owed(&card)).sum();
        let spare = state.rooms().spare();
        assert!(spare == 0 || spare + owed <= free(&card), "{told}: {spare} spare, {owed} owed");
    }
    drop((jobs, package));
    assert_eq!(spare(card.as_ref(), &state).unwrap(), free(&card), "seed {seed}: an ended job counts on nothing");
}

#[test]
fn jobs_of_many_files_keep_every_promise() {
    for cluster in [1, 32 << 10] {
        (1..=8).for_each(|seed| run(seed, cluster));
    }
}
