//! Paced reads and writes on a non-blocking socket.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::failure::Failure;
use crate::net::waits::{Deadline, STALL_BYTES, Wake};
use crate::platform::{Io, Sockets, Wait};

/// Paced retries before a slow peer goes to the poller.
const SPINS: u32 = 40;
/// The longest a blocking call holds the socket service.
const BLOCK_SLICE: Duration = Duration::from_secs(1);
/// The shortest blocking call.
const LEAST_BLOCK: Duration = Duration::from_millis(1);
/// A longer wait between two moves is a lull.
const LULL: Duration = Duration::from_millis(100);

/// Socket calls made, and how many had to wait.
pub static READS: AtomicU32 = AtomicU32::new(0);
pub static READ_WAITS: AtomicU32 = AtomicU32::new(0);
pub static WRITES: AtomicU32 = AtomicU32::new(0);
pub static WRITE_WAITS: AtomicU32 = AtomicU32::new(0);

/// One request's socket calls, for the debug log.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    pub reads: u32,
    pub read_waits: u32,
    pub read_bytes: u64,
    pub largest_read: usize,
    pub writes: u32,
    pub write_waits: u32,
    pub written_bytes: u64,
    pub largest_write: usize,
    /// Waits over `LULL` between calls that moved bytes.
    pub lulls: u32,
    pub lull_time: Duration,
    pub longest_lull: Duration,
    /// When bytes last moved.
    moved_at: Option<Instant>,
}

impl Tally {
    /// Notes bytes moving at `now`, and the lull before.
    fn moved(&mut self, now: Instant) {
        let wait = self.moved_at.replace(now).map_or(Duration::ZERO, |before| now.saturating_duration_since(before));
        if wait > LULL {
            self.lulls += 1;
            self.lull_time += wait;
            self.longest_lull = self.longest_lull.max(wait);
        }
    }

    /// A read call's bytes; none when it found nothing.
    pub fn read(&mut self, n: Option<usize>) {
        READS.fetch_add(1, Ordering::Relaxed);
        self.reads += 1;
        if let Some(n) = n {
            self.moved(Instant::now());
            self.read_bytes += n as u64;
            self.largest_read = self.largest_read.max(n);
        } else {
            READ_WAITS.fetch_add(1, Ordering::Relaxed);
            self.read_waits += 1;
        }
    }

    pub fn write(&mut self, n: Option<usize>) {
        WRITES.fetch_add(1, Ordering::Relaxed);
        self.writes += 1;
        if let Some(n) = n {
            self.moved(Instant::now());
            self.written_bytes += n as u64;
            self.largest_write = self.largest_write.max(n);
        } else {
            WRITE_WAITS.fetch_add(1, Ordering::Relaxed);
            self.write_waits += 1;
        }
    }
}

/// Waiting on a peer since it last moved enough.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Waiting allowed per `per` bytes moved.
    window: Duration,
    per: u64,
    waited: Duration,
    moved: u64,
}

impl Progress {
    pub fn new(window: Duration) -> Self {
        Self { window, per: STALL_BYTES, waited: Duration::ZERO, moved: 0 }
    }

    /// `window` in all, however many bytes move.
    pub fn whole(window: Duration) -> Self {
        Self { per: u64::MAX, ..Self::new(window) }
    }

    /// Starts a fresh window.
    pub fn restart(&mut self) {
        (self.waited, self.moved) = (Duration::ZERO, 0);
    }

    /// When a wait begun at `since` must end.
    pub(super) fn deadline(&self, since: Instant) -> Deadline {
        Deadline::at(since + self.window.saturating_sub(self.waited))
    }

    /// Counts a wait begun at `since` that moved `moved` bytes.
    pub(super) fn note(&mut self, since: Instant, moved: usize) {
        self.waited += since.elapsed();
        self.moved = self.moved.saturating_add(moved as u64);
        if self.moved >= self.per {
            self.restart();
        }
    }
}

fn stalled() -> io::Error {
    Failure::RequestTimeout.io(io::ErrorKind::TimedOut)
}

/// The `wait=block` trial: one blocking call; none if unsupported.
fn blocking<T>(
    stream: &TcpStream,
    until: Deadline,
    call: impl FnOnce(&TcpStream) -> io::Result<T>,
) -> Option<io::Result<T>> {
    let time = until.left().min(BLOCK_SLICE).max(LEAST_BLOCK);
    stream.set_read_timeout(Some(time)).and_then(|()| stream.set_write_timeout(Some(time))).ok()?;
    stream.set_nonblocking(false).ok()?;
    let done = call(stream);
    Some(stream.set_nonblocking(true).and(done))
}

/// Reads from a non-blocking socket, waiting until `until` at most.
pub fn recv(
    system: &(impl Sockets + ?Sized),
    io: &Io,
    stream: &TcpStream,
    buffer: &mut [u8],
    until: Deadline,
    tally: &mut Tally,
    progress: &mut Progress,
) -> io::Result<usize> {
    let since = Instant::now();
    let read = recv_until(system, io, stream, buffer, until.min(progress.deadline(since)), tally);
    progress.note(since, read.as_ref().map_or(0, |n| *n));
    read
}

/// Reads from a non-blocking socket, waiting until `until`.
fn recv_until(
    system: &(impl Sockets + ?Sized),
    io: &Io,
    stream: &TcpStream,
    buffer: &mut [u8],
    until: Deadline,
    tally: &mut Tally,
) -> io::Result<usize> {
    let length = buffer.len().min(io.read_max.max(1));
    let mut spins = 0;
    loop {
        match (&*stream).read(&mut buffer[..length]) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => tally.read(None),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            other => {
                tally.read(other.as_ref().ok().copied());
                return other;
            }
        }
        if until.is_past() {
            return Err(stalled());
        }
        if io.read_pause_ms > 0 && io.pauses_empty() && spins < SPINS {
            spins += 1;
            std::thread::sleep(Duration::from_millis(u64::from(io.read_pause_ms)).min(until.left()));
            continue;
        }
        let waited = (io.wait == Wait::Block)
            .then(|| blocking(stream, until, |stream| (&*stream).read(&mut buffer[..length])))
            .flatten();
        match waited {
            Some(Ok(n)) => {
                tally.read(Some(n));
                return Ok(n);
            }
            Some(Err(error)) if !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Err(error);
            }
            Some(Err(_)) => tally.read(None),
            None if !system.readable(stream.as_raw_fd(), until, Wake::Prompt)? => return Err(stalled()),
            None => {}
        }
    }
}

/// Writes all of `data`; fails after a long stall.
pub fn send_all(
    system: &(impl Sockets + ?Sized),
    io: &Io,
    stream: &TcpStream,
    mut data: &[u8],
    tally: &mut Tally,
    progress: &mut Progress,
) -> io::Result<()> {
    let pause = Duration::from_millis(u64::from(io.write_pause_ms));
    let mut since = Instant::now();
    let mut spins = 0;
    while !data.is_empty() {
        let length = data.len().min(io.write_max.max(1));
        match (&*stream).write(&data[..length]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                tally.write(Some(n));
                progress.note(since, n);
                since = Instant::now();
                data = &data[n..];
                spins = 0;
                // A partial write filled the socket; let it drain first.
                if n < length && !pause.is_zero() && io.pauses_short() {
                    std::thread::sleep(pause);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                tally.write(None);
                let until = progress.deadline(since);
                if until.is_past() {
                    return Err(stalled());
                }
                if !pause.is_zero() && io.pauses_empty() && spins < SPINS {
                    spins += 1;
                    std::thread::sleep(pause.min(until.left()));
                    continue;
                }
                let waited = (io.wait == Wait::Block)
                    .then(|| blocking(stream, until, |stream| (&*stream).write(&data[..length])))
                    .flatten();
                match waited {
                    Some(Ok(n)) => {
                        tally.write(Some(n));
                        progress.note(since, n);
                        since = Instant::now();
                        data = &data[n..];
                    }
                    Some(Err(error))
                        if !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
                    {
                        return Err(error);
                    }
                    None if !system.writable(stream.as_raw_fd(), until)? => return Err(stalled()),
                    Some(Err(_)) | None => {}
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_counts_until_enough_bytes_move() {
        let window = Duration::from_secs(10);
        let (mut progress, start) = (Progress::new(window), Instant::now());
        progress.waited = Duration::from_secs(4);
        assert_eq!(progress.deadline(start), Deadline::at(start + Duration::from_secs(6)));
        progress.note(Instant::now(), STALL_BYTES as usize - 1);
        assert!(progress.waited >= Duration::from_secs(4));
        progress.note(Instant::now(), 1);
        assert_eq!((progress.waited, progress.moved), (Duration::ZERO, 0));
    }

    #[test]
    fn a_whole_window_ends_however_much_moves() {
        let window = Duration::from_secs(5);
        let (mut progress, start) = (Progress::whole(window), Instant::now());
        progress.waited = Duration::from_secs(4);
        progress.note(Instant::now(), STALL_BYTES as usize * 100);
        assert!(progress.waited >= Duration::from_secs(4), "moving bytes buys no more time");
        progress.restart();
        assert_eq!(progress.deadline(start), Deadline::at(start + window));
    }

    #[test]
    fn long_waits_between_moves_count_as_lulls() {
        let start = Instant::now();
        let mut tally = Tally::default();
        let moves = [0, 16, 32, 250, 260, 900];
        moves.iter().for_each(|milliseconds| tally.moved(start + Duration::from_millis(*milliseconds)));
        assert_eq!((tally.lulls, tally.longest_lull), (2, Duration::from_millis(640)));
        assert_eq!(tally.lull_time, Duration::from_millis(218 + 640));
    }
}
