//! Many jobs at once, in an order a seed decides.

use super::packages::Package;
use super::room::{bring, free, left, small};
use super::*;
use crate::host::Making;

/// Numbers that look random and repeat with the seed.
pub(super) struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below.max(1)
    }
}

enum Sink {
    File(Box<dyn FileWrite>),
    Package(Package, Vec<u64>, Making),
}

struct Running {
    name: String,
    size: u64,
    done: u64,
    sink: Sink,
}

impl Running {
    /// Bytes to come that no file on the card holds.
    fn owed(&self, card: &Card) -> u64 {
        let Sink::Package(_, sizes, making) = &self.sink else {
            return card.whole(self.size) - card.whole(card.stat(&self.name).map_or(0, |found| found.size));
        };
        let (mut begin, mut owed) = (0, 0);
        for size in sizes {
            let held = match making {
                Making::AllAtOnce if self.done > 0 => *size,
                Making::Whole if self.done > begin => *size,
                _ => self.done.saturating_sub(begin).min(*size),
            };
            owed += card.whole(*size) - card.whole(held);
            begin += size;
        }
        owed
    }

    fn step(&mut self, bytes: u64) -> io::Result<()> {
        let bytes = bytes.min(self.size - self.done);
        match &mut self.sink {
            Sink::File(file) => bring(file.as_mut(), bytes, MB)?,
            Sink::Package(package, ..) => package.bring(bytes)?,
        }
        self.done += bytes;
        Ok(())
    }

    /// Ends the job; its files go unless they are kept.
    fn end(self, card: &Card, is_kept: bool) {
        let Running { name, sink, .. } = self;
        drop(sink);
        for entry in std::fs::read_dir(&card.root).unwrap().map(Result::unwrap) {
            if !is_kept && entry.file_name().to_string_lossy().starts_with(name.trim_start_matches('/')) {
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
    }
}

/// What the person does with the undo space meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meanwhile {
    Nothing,
    Restores,
    Empties,
}

/// Parts of at most 20 MB that make up `size`.
fn parts(dice: &mut Dice, size: u64) -> Vec<u64> {
    let (mut sizes, mut rest) = (Vec::new(), size);
    while rest > 0 {
        let next = (1 + dice.roll(20 * MB)).min(rest);
        sizes.push(next);
        rest -= next;
    }
    sizes
}

fn begin(card: &Arc<Card>, state: &Arc<State>, dice: &mut Dice, name: String, size: u64) -> Option<Running> {
    if dice.roll(3) == 0 {
        let (sizes, making) = (parts(dice, size), Making::ALL[dice.roll(3) as usize]);
        let package = Package::begin(card, state, &name, &sizes, making).ok()?;
        return Some(Running { name, size, done: 0, sink: Sink::Package(package, sizes, making) });
    }
    let room = Room::shared(&(card.clone() as Arc<dyn Fs>), state, size, 0, Takes::Later).ok()?;
    let file = room.file(card.as_ref(), &name, 0, size).unwrap();
    Some(Running { name, size, done: 0, sink: Sink::File(file) })
}

/// Runs jobs in the order `seed` gives; every promise holds.
fn storm(seed: u64, meanwhile: Meanwhile, cluster: u64) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (kept, size) = (dice.roll(7) as usize, 9 * MB + seed % 7 * (77 << 10));
    let (mut card, state) = small(&format!("storm-{seed}-{meanwhile:?}-{cluster}"), 100 * MB, kept, size);
    // Known clusters, so an entry's room is not overstated.
    card.cluster = Some(cluster);
    let card = Arc::new(card);
    let mut jobs: Vec<Running> = Vec::new();
    for made in 0..120 {
        let told = format!("seed {seed}, step {made}, {meanwhile:?}, clusters of {cluster}");
        let (before, was_free) = (left(&card, &state), free(&card));
        let mut owed: u64 = jobs.iter().map(|job| job.owed(&card)).sum();
        match dice.roll(16) {
            0..=2 if jobs.len() < 5 => {
                let size = 1 + dice.roll(45 * MB);
                let has_package = jobs.iter().any(|job| matches!(job.sink, Sink::Package(..)));
                let job = begin(&card, &state, &mut dice, format!("/new-{made}."), size);
                // The slot lets one package in at a time.
                if job.as_ref().is_some_and(|job| has_package && matches!(job.sink, Sink::Package(..))) {
                    job.unwrap().end(&card, false);
                } else {
                    jobs.extend(job);
                }
                owed += size;
            }
            3 if !jobs.is_empty() => {
                let at = dice.roll(jobs.len() as u64) as usize;
                jobs.swap_remove(at).end(&card, false);
            }
            4 if meanwhile == Meanwhile::Restores => {
                let listed = entries(card.as_ref(), &state).unwrap();
                if !listed.is_empty() {
                    let id = listed[dice.roll(listed.len() as u64) as usize].id;
                    restore(card.as_ref(), &state, id).unwrap();
                }
                continue;
            }
            4 if meanwhile == Meanwhile::Empties => {
                for entry in entries(card.as_ref(), &state).unwrap() {
                    forget(card.as_ref(), &state, entry.id, Warned::No).unwrap();
                }
                continue;
            }
            _ if !jobs.is_empty() => {
                let at = dice.roll(jobs.len() as u64) as usize;
                let bytes = 1 + dice.roll(20 * MB);
                let ended = jobs[at].step(bytes);
                if let Err(error) = &ended {
                    // Only a restored entry may cost a file its room.
                    let may_fail = meanwhile == Meanwhile::Restores && matches!(jobs[at].sink, Sink::File(_));
                    assert!(may_fail && is_full(error), "{told}: {} ended with {error}", jobs[at].name);
                }
                if ended.is_err() || jobs[at].done == jobs[at].size {
                    let is_kept = ended.is_ok() && dice.roll(2) == 0;
                    jobs.swap_remove(at).end(&card, is_kept);
                }
            }
            _ => {}
        }
        let still: u64 = jobs.iter().map(|job| job.owed(&card)).sum();
        let spare = state.rooms().spare();
        assert!(spare == 0 || spare + still <= free(&card), "{told}: {spare} spare, {still} owed");
        let gone = before - left(&card, &state).min(before);
        // A package keeps 4 MB free beside it.
        assert!(gone == 0 || was_free < owed + 5 * MB, "{told}: {gone} went, {was_free} free for {owed}");
    }
    for job in jobs {
        job.end(&card, false);
    }
    assert_eq!(spare(card.as_ref(), &state).unwrap(), free(&card), "seed {seed}: an ended job counts on nothing");
}

fn storms(meanwhile: Meanwhile) {
    for cluster in [1, 32 << 10] {
        (1..=6).for_each(|seed| storm(seed, meanwhile, cluster));
    }
}

#[test]
fn jobs_in_any_order_keep_every_promise() {
    storms(Meanwhile::Nothing);
}

#[test]
fn a_package_has_its_room_whatever_is_taken_back_meanwhile() {
    storms(Meanwhile::Restores);
}

#[test]
fn jobs_keep_their_room_while_the_undo_space_is_emptied() {
    storms(Meanwhile::Empties);
}
