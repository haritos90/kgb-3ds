//! Card readings that changed homebrew waits for.

use std::time::Duration;

use super::State;
use crate::failure::{Failure, Fault};
use crate::lock::{CondvarExt, LockExt};

/// Readings asked for and done, counted.
#[derive(Default)]
pub(super) struct CardReads {
    /// Something reads the card when asked.
    is_served: bool,
    asked: u64,
    done: u64,
}

impl State {
    /// From now on the card is read when asked.
    pub fn serve_card_reads(&self) {
        self.card_reads.locked().is_served = true;
    }

    /// Stops serving card readings and wakes anyone waiting.
    pub fn stop_card_reads(&self) {
        let mut reads = self.card_reads.locked();
        reads.is_served = false;
        drop(reads);
        self.card_read.notify_all();
    }

    /// Asks for a card reading; none when nothing reads it.
    pub fn ask_card_read(&self) -> Option<u64> {
        let mut reads = self.card_reads.locked();
        reads.is_served.then(|| {
            reads.asked += 1;
            reads.asked
        })
    }

    /// The newest reading asked for and not yet done.
    pub fn card_read_asked(&self) -> Option<u64> {
        let reads = self.card_reads.locked();
        (reads.is_served && reads.done < reads.asked).then_some(reads.asked)
    }

    /// Readings up to `asked` are done.
    pub fn card_read_done(&self, asked: u64) {
        let mut reads = self.card_reads.locked();
        reads.done = reads.done.max(asked);
        drop(reads);
        self.card_read.notify_all();
    }

    /// Waits at most `limit` for reading `asked`; false without it.
    pub fn await_card_read(&self, asked: u64, limit: Duration) -> bool {
        let reads = self.card_reads.locked();
        self.card_read.wait_timeout_while_locked(reads, limit, |reads| reads.is_served && reads.done < asked).done
            >= asked
    }

    /// Asks for a reading; says if it came late.
    pub fn await_listed(&self, limit: Duration) -> Option<Fault> {
        let asked = self.ask_card_read()?;
        let reads = self.card_reads.locked();
        let reads =
            self.card_read.wait_timeout_while_locked(reads, limit, |reads| reads.is_served && reads.done < asked);
        (reads.is_served && reads.done < asked).then(|| Failure::ListStale.into())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::config::Settings;
    use crate::failure::Failure;
    use crate::period::REFRESH_LIMIT;
    use crate::state::State;
    use crate::tests::waiting::wait_some;

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn work_waits_for_a_reading_that_began_after_it_asked() {
        let state = State::new(Settings::default());
        assert_eq!(state.ask_card_read(), None);
        state.serve_card_reads();
        let (first, second) = (state.ask_card_read(), state.ask_card_read());
        assert_eq!((first, second, state.card_read_asked()), (Some(1), Some(2), Some(2)));
        state.card_read_done(1);
        assert!(state.await_card_read(1, Duration::ZERO) && !state.await_card_read(2, Duration::ZERO));
        let reader = state.clone();
        let done = std::thread::spawn(move || reader.card_read_done(2));
        assert!(state.await_card_read(2, REFRESH_LIMIT));
        assert!(done.join().is_ok() && state.card_read_asked().is_none());
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_list_that_is_not_read_in_time_is_stale_and_a_read_one_or_none_is_not() {
        let state = State::new(Settings::default());
        assert_eq!(state.await_listed(Duration::ZERO), None, "nothing reads the card");
        state.serve_card_reads();
        let stale = state.await_listed(Duration::from_millis(10));
        assert_eq!(stale.map(|fault| fault.failure), Some(Failure::ListStale));
        // The late reading ends before the next is asked.
        state.card_read_done(state.card_read_asked().unwrap_or_default());
        let reader = state.clone();
        let read = std::thread::spawn(move || {
            reader.card_read_done(wait_some(|| reader.card_read_asked(), "a reading asked for"));
        });
        assert_eq!(state.await_listed(REFRESH_LIMIT), None);
        assert!(read.join().is_ok());
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn stopping_card_reads_wakes_waiters_at_once() {
        use std::sync::mpsc::channel;

        use crate::tests::waiting::{LONG, PATIENCE, wait_until};

        let state = State::new(Settings::default());
        state.serve_card_reads();
        let (tells, told) = channel();
        let waiter = state.clone();
        std::thread::scope(|scope| {
            scope.spawn(move || tells.send(waiter.await_listed(LONG)).unwrap());
            wait_until(|| state.card_read_asked().is_some(), "waiter never asked for a reading");
            state.stop_card_reads();
            assert_eq!(told.recv_timeout(PATIENCE).expect("waiter never woke"), None);
        });
        assert!(state.card_read_asked().is_none() && state.ask_card_read().is_none());
        // A direct waiter wakes and reports false.
        state.serve_card_reads();
        let asked = state.ask_card_read().unwrap();
        let (tells, told) = channel();
        let waiter = state.clone();
        std::thread::scope(|scope| {
            scope.spawn(move || tells.send(waiter.await_card_read(asked, LONG)).unwrap());
            state.stop_card_reads();
            assert!(!told.recv_timeout(PATIENCE).expect("direct waiter never woke"));
        });
    }
}
