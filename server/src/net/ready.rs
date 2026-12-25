//! The wait for a connection's next request.

use std::os::fd::AsRawFd;
use std::time::Instant;

use super::Pool;
use super::waits::{Deadline, UNHEARD_TIMEOUT, WAITING_CHECK, Wake};
use crate::http::{Arrival, Connection};

/// Whether the next request comes before the keep-alive ends.
pub(super) fn is_ready(pool: &Pool, connection: &mut Connection, silent_since: &mut Option<Instant>) -> bool {
    let (began, deadline) = (Instant::now(), Deadline::after(pool.timeouts.keep_alive));
    loop {
        if pool.context.is_stopped() {
            return false;
        }
        if connection.has_buffered() {
            return true;
        }
        let wait = Deadline::after(deadline.left().min(pool.timeouts.check));
        // A client mid-burst is heard at once; later, lazily.
        let wake = if began.elapsed() < WAITING_CHECK { Wake::Prompt } else { Wake::Idle(pool.context.stop_flag()) };
        let heard = pool.context.system.readable(connection.stream.as_raw_fd(), wait, wake);
        match heard {
            Ok(true) => match connection.arrival() {
                Arrival::Request => {
                    *silent_since = None;
                    pool.context.state.note_heard(pool.context.buffers);
                    return true;
                }
                Arrival::Gone => return false,
                Arrival::Nothing => {}
            },
            Ok(false) => {}
            Err(_) => return false,
        }
        let now = pool.context.state.now();
        if silent_since.take_if(|since| now.saturating_duration_since(*since) >= UNHEARD_TIMEOUT).is_some() {
            pool.silence.note(connection.peer, now);
        }
        if pool.wants_worker_of(connection.peer) || deadline.is_past() {
            return false;
        }
    }
}
