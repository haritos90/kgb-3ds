//! Chains that passed, so a repeat skips the path search.

use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::lock::LockExt;

/// Chains kept at most; the one unused longest goes first.
pub(super) const KEPT_CHAINS: usize = 8;

/// SHA-256 over every certificate in order, each after its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ChainHash([u8; 32]);

impl ChainHash {
    #[optimize(size)]
    pub fn of(chain: &[&[u8]]) -> ChainHash {
        let hash = chain.iter().fold(Sha256::new(), |hash, certificate| {
            hash.chain_update((certificate.len() as u64).to_be_bytes()).chain_update(certificate)
        });
        ChainHash(hash.finalize().into())
    }
}

/// The floors at which one found path holds, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Floors {
    /// The floor it was found at.
    pub from: u64,
    /// The earliest end on it.
    pub until: u64,
}

/// A chain that passed, and when.
#[derive(Clone, Copy, Debug)]
struct Entry {
    chain: ChainHash,
    floors: Floors,
}

/// Chains kept for one set of roots, latest use first.
#[derive(Debug, Default)]
pub(super) struct Kept(Mutex<[Option<Entry>; KEPT_CHAINS]>);

/// Where `chain` is among `entries`.
#[optimize(size)]
fn position(entries: &[Option<Entry>], chain: &ChainHash) -> Option<usize> {
    entries.iter().position(|entry| entry.is_some_and(|entry| entry.chain == *chain))
}

impl Kept {
    /// Whether `chain` passed, by a path that holds at `floor`.
    #[optimize(size)]
    pub fn holds(&self, chain: &ChainHash, floor: u64) -> bool {
        let mut entries = self.0.locked();
        let Some(used) = position(&*entries, chain).and_then(|at| entries.get_mut(..=at)) else { return false };
        used.rotate_right(1);
        let latest = used.first().copied().flatten();
        latest.is_some_and(|Entry { floors, .. }| (floors.from..=floors.until).contains(&floor))
    }

    #[optimize(size)]
    fn keep(&self, entry: Entry) {
        let mut entries = self.0.locked();
        let at = position(&*entries, &entry.chain).unwrap_or(KEPT_CHAINS - 1);
        if let Some(moved) = entries.get_mut(..=at) {
            moved.rotate_right(1);
        }
        if let Some(first) = entries.first_mut() {
            *first = Some(entry);
        }
    }

    #[optimize(size)]
    fn forget(&self, chain: &ChainHash) {
        let mut entries = self.0.locked();
        if let Some(moved) = position(&*entries, chain).and_then(|at| entries.get_mut(at..)) {
            moved.rotate_left(1);
            if let Some(last) = moved.last_mut() {
                *last = None;
            }
        }
    }

    #[optimize(size)]
    pub fn forget_all(&self) {
        *self.0.locked() = [None; KEPT_CHAINS];
    }
}

/// When the search that passed a chain was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Searched {
    /// On this connection.
    Now,
    /// On an earlier one.
    Before,
}

/// A chain that passed, kept once its server proved itself.
#[derive(Clone, Copy, Debug)]
pub struct Passed<'r> {
    /// The chains of the roots it passed against.
    pub(super) kept: &'r Kept,
    pub(super) chain: ChainHash,
    /// Where a newly found path holds; none if kept before.
    pub(super) found: Option<Floors>,
}

impl Passed<'_> {
    #[optimize(size)]
    pub fn searched(&self) -> Searched {
        if self.found.is_some() { Searched::Now } else { Searched::Before }
    }

    /// Lets later connections skip the search; the server proved itself.
    #[optimize(size)]
    pub fn keep(&self) {
        if let Some(floors) = self.found {
            self.kept.keep(Entry { chain: self.chain, floors });
        }
    }

    /// Makes the next connection search again.
    #[optimize(size)]
    pub fn forget(&self) {
        self.kept.forget(&self.chain);
    }
}
