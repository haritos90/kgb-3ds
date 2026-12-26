//! Blocks passed in order from one thread to another.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::lock::{CondvarExt, LockExt};

struct Line<T> {
    blocks: VecDeque<T>,
    /// The most blocks that wait at once.
    room: usize,
    /// One of the two ends is gone.
    is_closed: bool,
}

impl<T> Line<T> {
    fn is_idle(&self) -> bool {
        self.blocks.is_empty() && !self.is_closed
    }
}

/// One variable per waiter: a wake can reach no other.
struct Shared<T> {
    line: Mutex<Line<T>>,
    /// Wakes the receiver.
    filled: Condvar,
    /// Wakes the sender.
    freed: Condvar,
}

pub(super) struct Sender<T>(Arc<Shared<T>>);

pub(super) struct Receiver<T>(Arc<Shared<T>>);

/// What the receiver got.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next<T> {
    Block(T),
    /// Nothing came in time.
    Late,
    /// The sender is gone and no block waits.
    Ended,
}

/// A queue where at most `room` blocks wait.
pub(super) fn queue<T>(room: usize) -> (Sender<T>, Receiver<T>) {
    let line = Line { blocks: VecDeque::with_capacity(room), room, is_closed: false };
    let shared = Arc::new(Shared { line: Mutex::new(line), filled: Condvar::new(), freed: Condvar::new() });
    (Sender(shared.clone()), Receiver(shared))
}

impl<T> Sender<T> {
    /// Adds `block` once there is room; false without a receiver.
    pub fn send(&self, block: T) -> bool {
        let mut line = self.0.line.locked();
        while line.blocks.len() >= line.room && !line.is_closed {
            line = self.0.freed.wait_locked(line);
        }
        if line.is_closed {
            return false;
        }
        line.blocks.push_back(block);
        drop(line);
        self.0.filled.notify_all();
        true
    }
}

impl<T> Receiver<T> {
    /// The next block, or none after the sender's last.
    pub fn next(&self) -> Option<T> {
        let mut line = self.0.line.locked();
        while line.is_idle() {
            line = self.0.filled.wait_locked(line);
        }
        self.take(line)
    }

    /// The next block, waited for at most `patience`.
    pub fn next_within(&self, patience: Duration) -> Next<T> {
        let line = self.0.line.locked();
        let line = self.0.filled.wait_timeout_while_locked(line, patience, |line| line.is_idle());
        if line.is_idle() {
            return Next::Late;
        }
        self.take(line).map_or(Next::Ended, Next::Block)
    }

    /// Takes a block and wakes a sender waiting for room.
    fn take(&self, mut line: MutexGuard<'_, Line<T>>) -> Option<T> {
        let block = line.blocks.pop_front();
        drop(line);
        self.0.freed.notify_all();
        block
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        self.0.line.locked().is_closed = true;
        self.0.filled.notify_all();
    }
}

impl<T> Drop for Receiver<T> {
    /// Frees the blocks no one takes any more.
    fn drop(&mut self) {
        let mut line = self.0.line.locked();
        line.is_closed = true;
        let left = std::mem::take(&mut line.blocks);
        drop(line);
        self.0.freed.notify_all();
        drop(left);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use super::*;
    use crate::tests::waiting::{LONG, PATIENCE, at_once, is_silent};

    /// What `take` returns when `act` comes while it waits.
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn waited<R: Send + 'static>(
        take: impl FnOnce(&Receiver<u8>) -> R + Send + 'static,
        act: impl FnOnce(Sender<u8>) -> Option<Sender<u8>>,
    ) -> R {
        let (sender, receiver) = queue(1);
        let (got, gets) = mpsc::channel();
        let taking = thread::spawn(move || got.send(take(&receiver)).unwrap());
        assert!(is_silent(&gets), "an empty queue is waited for");
        // Kept, the sender wakes no one by leaving.
        let _kept = act(sender);
        let taken = at_once(|| gets.recv_timeout(PATIENCE).unwrap());
        taking.join().unwrap();
        taken
    }

    #[test]
    fn blocks_leave_in_order_and_outlive_the_sender() {
        let (sender, receiver) = queue(3);
        assert!([1, 2, 3].map(|block| sender.send(block)).iter().all(|is_sent| *is_sent));
        assert_eq!((receiver.next(), receiver.next_within(Duration::ZERO)), (Some(1), Next::Block(2)));
        drop(sender);
        assert_eq!(receiver.next_within(Duration::ZERO), Next::Block(3));
        assert_eq!((receiver.next_within(Duration::ZERO), receiver.next()), (Next::Ended, None));
    }

    #[test]
    fn an_empty_queue_with_a_sender_is_late() {
        let (_sender, receiver) = queue::<u8>(1);
        assert_eq!(receiver.next_within(Duration::ZERO), Next::Late);
    }

    #[test]
    fn a_lost_receiver_frees_the_blocks_and_refuses_more() {
        let (sender, receiver) = queue(2);
        let block = Arc::new(());
        assert!(sender.send(block.clone()));
        drop(receiver);
        assert_eq!(Arc::strong_count(&block), 1);
        assert!(!sender.send(block));
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_full_queue_holds_the_sender_until_a_block_leaves() {
        let (sender, receiver) = queue(2);
        assert!(sender.send(0) && sender.send(1));
        let (sent, sends) = mpsc::channel();
        let filling = thread::spawn(move || (2..100).for_each(|block| sent.send(sender.send(block)).unwrap()));
        assert!(is_silent(&sends), "a full queue is waited for");
        assert_eq!(receiver.next(), Some(0));
        assert_eq!(sends.recv_timeout(PATIENCE), Ok(true));
        assert!(is_silent(&sends), "one block leaves room for one");
        assert!(std::iter::from_fn(|| receiver.next()).eq(1..100));
        filling.join().unwrap();
        assert!(sends.iter().all(|is_sent| is_sent));
    }

    #[test]
    fn a_block_ends_the_receivers_wait() {
        let act = |sender: Sender<u8>| sender.send(7).then_some(sender);
        assert_eq!(waited(Receiver::next, act), Some(7));
        assert_eq!(waited(|receiver| receiver.next_within(LONG), act), Next::Block(7));
    }

    #[test]
    fn a_sender_that_leaves_ends_the_receivers_wait() {
        let act = |sender| {
            drop(sender);
            None
        };
        assert_eq!(waited(Receiver::next, act), None);
        assert_eq!(waited(|receiver| receiver.next_within(LONG), act), Next::Ended);
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_receiver_that_leaves_releases_a_waiting_sender() {
        let (sender, receiver) = queue(1);
        let filling = thread::spawn(move || (0..9).take_while(|block| sender.send(*block)).count());
        assert_eq!(receiver.next(), Some(0));
        drop(receiver);
        // One left, and one more had room at most.
        assert!((1..=2).contains(&filling.join().unwrap()));
    }
}
