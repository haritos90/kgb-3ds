//! Connections waiting for a worker, and each address's share.

use std::collections::VecDeque;
use std::net::{IpAddr, TcpStream};
use std::sync::Arc;
use std::time::Instant;

use crate::state::Era;

/// Workers at most; one stays, the others end after resting.
pub(super) const WORKERS: usize = 6;
/// Connections that may wait for a free worker.
pub(super) const MAX_WAITING_CONNECTIONS: usize = 8;
/// Workers an address holds until a request is let in.
const WORKER_SHARE: usize = WORKERS / 2;
/// Its connections that may wait beside those.
const WAITING_SHARE: usize = MAX_WAITING_CONNECTIONS / 2;
/// Addresses remembered as let in; the oldest goes first.
const MAX_KNOWN: usize = 32;

pub(super) struct Pending {
    pub id: u64,
    pub stream: Arc<TcpStream>,
    pub peer: IpAddr,
    /// When it began to wait.
    pub since: Instant,
}

/// Connections waiting for a worker, and the workers.
#[derive(Default)]
pub(super) struct Queue {
    /// The longest waiting first.
    pub waiting: VecDeque<Pending>,
    /// Workers waiting for a connection.
    pub idle: usize,
    /// Workers running.
    pub live: usize,
    /// Whose connection each busy worker holds.
    served: Vec<IpAddr>,
    /// Addresses let in, and the era that did it.
    known: VecDeque<(IpAddr, Era)>,
}

impl Queue {
    fn is_known(&self, peer: IpAddr, era: Era) -> bool {
        self.known.contains(&(peer, era))
    }

    fn served_of(&self, peer: IpAddr) -> usize {
        self.served.iter().filter(|held| **held == peer).count()
    }

    /// Whether `peer` may hold one worker more.
    fn may_take(&self, peer: IpAddr, era: Era) -> bool {
        self.is_known(peer, era) || self.served_of(peer) < WORKER_SHARE
    }

    /// Whether one more connection of `peer` may wait.
    pub fn has_room(&self, peer: IpAddr, era: Era) -> bool {
        if self.waiting.len() >= MAX_WAITING_CONNECTIONS {
            return false;
        }
        // Those a free worker takes next hardly wait.
        let free = WORKERS.saturating_sub(self.served.len());
        let leaving = free.min(WORKER_SHARE.saturating_sub(self.served_of(peer)));
        let waits = self.waiting.iter().filter(|item| item.peer == peer).count();
        waits < WAITING_SHARE + leaving || self.is_known(peer, era)
    }

    /// The first waiting connection that may have a worker now.
    pub fn take(&mut self, era: Era) -> Option<Pending> {
        let at = self.waiting.iter().position(|item| self.may_take(item.peer, era))?;
        let item = self.waiting.remove(at)?;
        self.served.push(item.peer);
        Some(item)
    }

    /// A worker let go of a connection of `peer`.
    pub fn leave(&mut self, peer: IpAddr) {
        if let Some(at) = self.served.iter().position(|held| *held == peer) {
            self.served.swap_remove(at);
        }
    }

    /// Remembers `peer`: its share is everything from now on.
    pub fn let_in(&mut self, peer: IpAddr, era: Era) {
        self.known.retain(|(known, since)| *known != peer && *since == era);
        if self.known.len() >= MAX_KNOWN {
            self.known.pop_front();
        }
        self.known.push_back((peer, era));
    }

    /// Whether another waits for the worker that serves `peer`.
    pub fn wants_worker_of(&self, peer: IpAddr, era: Era) -> bool {
        self.waiting.iter().any(|item| item.peer == peer || self.may_take(item.peer, era))
    }

    /// Whether a waiting connection finds no worker to take it.
    pub fn is_crowded(&self, era: Era) -> bool {
        let ready = self.waiting.iter().filter(|item| self.may_take(item.peer, era)).count();
        ready > self.idle && self.live >= WORKERS
    }
}
