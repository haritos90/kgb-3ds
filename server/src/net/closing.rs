//! Closed connections, kept until their client read the reply.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::lock::LockExt;

/// Closing connections kept at most; more push the oldest out.
const MAX_CLOSING: usize = 16;
/// Bytes read from one connection at a time.
const SWEEP_BYTES: usize = 1024;
/// Reads per connection and sweep; a flood waits.
const SWEEP_READS: usize = 8;

/// A half-closed connection and when it goes.
struct Lingering {
    stream: Arc<TcpStream>,
    until: Instant,
}

#[derive(Default)]
struct Kept {
    lingering: VecDeque<Lingering>,
    /// Set once the server stopped; nothing more is kept.
    is_shut: bool,
}

/// The connections whose last reply may still be in flight.
#[derive(Default)]
pub(super) struct Closing(Mutex<Kept>);

impl Closing {
    /// Half-closes `stream` and keeps it for up to `most`.
    pub fn keep(&self, stream: Arc<TcpStream>, most: Duration) {
        // A client that left cannot be told.
        let _ = stream.shutdown(Shutdown::Write);
        let mut kept = self.0.locked();
        if kept.is_shut || stream.set_nonblocking(true).is_err() {
            return;
        }
        if kept.lingering.len() >= MAX_CLOSING {
            kept.lingering.pop_front();
        }
        kept.lingering.push_back(Lingering { stream, until: Instant::now() + most });
    }

    pub fn length(&self) -> usize {
        self.0.locked().lingering.len()
    }

    pub fn is_empty(&self) -> bool {
        self.length() == 0
    }

    /// Lets go of those closed by their client or due.
    pub fn sweep(&self) {
        let now = Instant::now();
        let mut scratch = [0; SWEEP_BYTES];
        self.0.locked().lingering.retain(|lingering| now < lingering.until && is_open(&lingering.stream, &mut scratch));
    }

    /// Lets go of all, and keeps no more.
    pub fn shut(&self) {
        let mut kept = self.0.locked();
        kept.is_shut = true;
        kept.lingering.clear();
    }
}

#[cfg(test)]
impl Closing {
    /// While held, whoever tends or adds a connection waits.
    pub fn held(&self) -> impl Drop + '_ {
        self.0.locked()
    }
}

/// Reads what the client sent; false once it closed.
fn is_open(mut stream: &TcpStream, scratch: &mut [u8]) -> bool {
    for _ in 0..SWEEP_READS {
        match stream.read(scratch) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    true
}
