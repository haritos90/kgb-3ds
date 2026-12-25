//! Every socket wait: its deadline and the named bounds.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use std::{fmt, io};

use embedded_io::ErrorKind;

/// How long a request head may take to arrive.
pub const REQUEST_HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// The same while other connections wait for a worker.
pub const CROWDED_HEAD_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a drained or XML body may take.
pub const SMALL_BODY_TIMEOUT: Duration = Duration::from_secs(10);
/// Waiting allowed per `STALL_BYTES` a transfer moves.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// Bytes a transfer must move per stall window.
pub const STALL_BYTES: u64 = 64 * 1024;
/// An idle kept connection is closed after this long.
pub const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(15);
/// Longer than a first packet lost twice takes to arrive.
pub const UNHEARD_TIMEOUT: Duration = Duration::from_secs(5);
/// Time to try a second device after the first failed.
pub const SILENCE_LAPSE: Duration = Duration::from_mins(3);
/// How long a connection may wait for a worker.
pub const QUEUE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a closing client may take to read.
pub const LINGER_TIMEOUT: Duration = Duration::from_secs(2);
/// The same when the last reply is old.
pub const IDLE_LINGER_TIMEOUT: Duration = Duration::from_millis(100);
/// How long a stop waits for each network thread.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(1);
/// How long connecting to a site may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a site may stay silent.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
/// How long one name lookup may wait.
pub const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);
/// A clock check whole, its lookup, and one server's share.
pub const CLOCK_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
pub const CLOCK_LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);
pub const CLOCK_SERVER_TIMEOUT: Duration = Duration::from_millis(1500);
/// How often an idle connection looks for others waiting.
pub const WAITING_CHECK: Duration = Duration::from_secs(1);
/// Accept waits renew this often; a stop ends them first.
pub const ACCEPT_RENEW: Duration = Duration::from_secs(60);
/// The pause after an accept that failed.
pub const ACCEPT_RETRY: Duration = Duration::from_millis(50);
/// How often closing connections are read.
pub const SWEEP: Duration = Duration::from_millis(50);
/// How long a fetch waits for its head, as FBI.
pub const LINK_HEAD_TIMEOUT: Duration = Duration::from_secs(100);
/// Waiting a fetched body may take per `SLOW_BYTES`.
pub const SLOW_TIMEOUT: Duration = Duration::from_mins(3);
/// Bytes a fetched body must bring in that time.
pub const SLOW_BYTES: u64 = 3 * STALL_BYTES;
/// Bytes without one of the body: over three TLS records.
const MOST_EMPTY_BYTES: u64 = 64 * 1024;
/// The longest a fetch waits without a cancel check.
pub const CANCEL_CHECK: Duration = Duration::from_millis(250);

/// The longest wait a deadline holds.
const LONGEST_WAIT: Duration = Duration::from_hours(24);

/// When a wait must end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Deadline(Instant);

impl Deadline {
    /// `wait` from now, a day at most.
    pub fn after(wait: Duration) -> Deadline {
        Deadline(Instant::now() + wait.min(LONGEST_WAIT))
    }

    pub const fn at(instant: Instant) -> Deadline {
        Deadline(instant)
    }

    /// Now: a wait that only looks.
    pub fn now() -> Deadline {
        Deadline(Instant::now())
    }

    /// The time left; zero once passed.
    pub fn left(self) -> Duration {
        self.0.saturating_duration_since(Instant::now())
    }

    pub fn is_past(self) -> bool {
        self.left().is_zero()
    }

    pub fn instant(self) -> Instant {
        self.0
    }
}

/// Whether a socket wait wants its news at once.
#[derive(Clone, Copy, Debug)]
pub enum Wake<'a> {
    /// Ready bytes are wanted at once.
    Prompt,
    /// May be heard late; ends once the flag is set.
    Idle(&'a Arc<AtomicBool>),
}

/// How a watched wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// Ready, or nothing stops it.
    Ready,
    /// The wait, or the head's deadline, passed.
    TimedOut,
    Cancelled,
}

/// The least a body must bring while waited for.
struct Pace {
    window: Duration,
    least: u64,
    waited: Cell<Duration>,
    moved: Cell<u64>,
}

impl Pace {
    fn begin(&self) {
        self.waited.set(Duration::ZERO);
        self.moved.set(0);
    }

    /// Whether a whole window brought too little.
    fn is_slow(&self) -> bool {
        if self.waited.get() < self.window {
            return false;
        }
        let is_slow = self.moved.get() < self.least;
        if !is_slow {
            self.begin();
        }
        is_slow
    }
}

/// Why a read or write moved nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// The site took too long.
    TimedOut,
    Cancelled,
    Broken,
}

/// Its name; the client turns it into a `FetchError`.
impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for Lost {}

impl embedded_io::Error for Lost {
    fn kind(&self) -> ErrorKind {
        match self {
            Lost::TimedOut => ErrorKind::TimedOut,
            Lost::Cancelled => ErrorKind::Interrupted,
            Lost::Broken => ErrorKind::Other,
        }
    }
}

/// The cancel of a fetch that has none.
pub fn never() -> bool {
    false
}

/// What a fetch's waits heed: cancel, head deadline, pace.
pub struct Watch<'a> {
    stop: &'a dyn Fn() -> bool,
    /// While the head is read; none after.
    head: Cell<Option<Deadline>>,
    pace: Option<Pace>,
    /// Bytes off the socket since the body last grew.
    empty: Cell<u64>,
}

impl<'a> Watch<'a> {
    /// A fetch whose head must arrive within `limit`.
    pub fn new(stop: &'a dyn Fn() -> bool, limit: Duration) -> Watch<'a> {
        Watch { stop, head: Cell::new(Some(Deadline::after(limit))), pace: None, empty: Cell::default() }
    }

    /// Ends a body bringing under `least` per `window` waited.
    pub fn paced(self, window: Duration, least: u64) -> Watch<'a> {
        let pace = Pace { window, least, waited: Cell::default(), moved: Cell::default() };
        Watch { pace: Some(pace), ..self }
    }

    /// The head arrived; idle waits and pace bound the body.
    pub fn head_read(&self) {
        self.head.set(None);
        self.empty.set(0);
        self.pace.iter().for_each(Pace::begin);
    }

    /// Counts bytes of the answer itself, out of their records.
    pub fn moved(&self, bytes: usize) {
        if bytes > 0 {
            self.empty.set(0);
        }
        if let Some(pace) = &self.pace {
            pace.moved.set(pace.moved.get().saturating_add(bytes as u64));
        }
    }

    pub fn is_paced(&self) -> bool {
        self.pace.is_some()
    }

    /// The head's deadline, while it is read.
    pub fn head(&self) -> Option<Deadline> {
        self.head.get()
    }

    /// Whether a cancel, time or an empty body ends it.
    pub fn check(&self) -> Waited {
        let is_late = match self.head.get() {
            Some(head) => head.is_past(),
            None => self.empty.get() > MOST_EMPTY_BYTES,
        };
        if (self.stop)() {
            Waited::Cancelled
        } else if is_late || self.pace.as_ref().is_some_and(Pace::is_slow) {
            Waited::TimedOut
        } else {
            Waited::Ready
        }
    }

    /// As `check`, and whether `until` passed.
    pub fn check_by(&self, until: Deadline) -> Waited {
        match self.check() {
            Waited::Ready if until.is_past() => Waited::TimedOut,
            waited => waited,
        }
    }

    /// Asks `ready` in short slices until `until`, heeding the watch.
    pub fn wait(&self, until: Deadline, mut ready: impl FnMut(Deadline) -> io::Result<bool>) -> io::Result<Waited> {
        let until = self.head.get().map_or(until, |head| head.min(until));
        loop {
            match self.check_by(until) {
                Waited::Ready => {}
                ended => return Ok(ended),
            }
            let asked = Instant::now();
            let is_ready = ready(until.min(Deadline::after(CANCEL_CHECK)))?;
            if let Some(pace) = &self.pace {
                // A console that slept meanwhile counts no more.
                pace.waited.set(pace.waited.get() + asked.elapsed().min(CANCEL_CHECK));
            }
            if is_ready {
                return Ok(Waited::Ready);
            }
        }
    }

    /// Repeats `call` until a socket's bytes move; `ready` waits.
    pub fn until_moved(
        &self,
        mut call: impl FnMut() -> io::Result<usize>,
        mut ready: impl FnMut(Deadline) -> io::Result<bool>,
    ) -> Result<usize, Lost> {
        let until = Deadline::after(FETCH_TIMEOUT);
        // First: a site that never pauses is never waited for.
        let mut waited = self.check();
        loop {
            match waited {
                Waited::Ready => {}
                Waited::TimedOut => return Err(Lost::TimedOut),
                Waited::Cancelled => return Err(Lost::Cancelled),
            }
            match call() {
                Ok(moved) => {
                    self.empty.set(self.empty.get().saturating_add(moved as u64));
                    return Ok(moved);
                }
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                Err(_) => return Err(Lost::Broken),
            }
            waited = self.wait(until, &mut ready).map_err(|_| Lost::Broken)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::tests::waiting::{LONG, at_once, linger, wait_until};

    #[test]
    fn a_deadline_counts_down_and_passes() {
        let (late, first) = (Deadline::after(LONG), Deadline::after(LONG).left());
        assert!(!late.is_past() && first <= LONG);
        wait_until(|| late.left() < first, "the time left counts down");
        assert!(Deadline::now().is_past() && Deadline::now() <= late);
        assert!(!Deadline::after(Duration::MAX).is_past());
        let soon = Deadline::after(Duration::from_millis(1));
        wait_until(|| soon.is_past(), "it passes");
        assert!(soon.left().is_zero());
    }

    #[test]
    fn a_watched_wait_ends_at_the_head_deadline_or_soon_after_a_cancel() {
        let stop = AtomicBool::new(false);
        let is_stopped = || stop.load(Ordering::Relaxed);
        let watch = Watch::new(&is_stopped, Duration::from_millis(20));
        // A socket that never becomes ready.
        let silent = |slice: Deadline| -> io::Result<bool> {
            linger(slice.left());
            Ok(false)
        };
        assert_eq!(at_once(|| watch.wait(Deadline::after(LONG), silent)).unwrap(), Waited::TimedOut);
        assert_eq!(watch.check(), Waited::TimedOut);
        watch.head_read();
        assert_eq!((watch.check(), watch.head()), (Waited::Ready, None));
        let mut slices = 0;
        let cancelled = |slice: Deadline| -> io::Result<bool> {
            assert!(slice.left() <= CANCEL_CHECK, "a cancel would wait {:?}", slice.left());
            slices += 1;
            stop.store(slices == 3, Ordering::Relaxed);
            Ok(false)
        };
        assert_eq!(watch.wait(Deadline::after(LONG), cancelled).unwrap(), Waited::Cancelled);
        assert_eq!(slices, 3, "heard before the next slice");
    }

    #[test]
    fn a_body_that_only_trickles_ends_and_a_steady_one_goes_on() {
        let never = || false;
        let (step, window) = (Duration::from_millis(5), Duration::from_millis(50));
        let arrives = |_: Deadline| -> io::Result<bool> {
            linger(step);
            Ok(true)
        };
        let read = |watch: &Watch<'_>, bytes: usize| {
            (0..100).find(|_| {
                let waited = watch.wait(Deadline::after(FETCH_TIMEOUT), arrives).unwrap();
                watch.moved(bytes);
                waited == Waited::TimedOut
            })
        };
        let watch = || Watch::new(&never, LINK_HEAD_TIMEOUT).paced(window, 100);
        let trickling = watch();
        assert!(read(&trickling, 1).is_some_and(|ended| ended <= 10));
        assert_eq!(trickling.check(), Waited::TimedOut);
        assert_eq!(read(&watch(), 100), None);
        assert_eq!(read(&Watch::new(&never, LINK_HEAD_TIMEOUT), 1), None);
        // A quick start makes up for no slow rest.
        let fading = watch();
        fading.moved(1 << 20);
        assert!(read(&fading, 1).is_some_and(|ended| ended <= 20));
        // Time spent on anything but waiting never counts.
        let busy = watch();
        linger(2 * window);
        assert_eq!(busy.check(), Waited::Ready);
        // What the head took is not the body's.
        let late = watch();
        let silent = |slice: Deadline| arrives(slice).map(|_| false);
        assert_eq!(late.wait(Deadline::after(2 * window), silent).unwrap(), Waited::TimedOut);
        late.head_read();
        assert_eq!(late.check(), Waited::Ready);
    }

    #[test]
    fn a_socket_that_is_never_quiet_is_still_watched() {
        let stop = AtomicBool::new(false);
        let is_stopped = || stop.load(Ordering::Relaxed);
        let read = |watch: &Watch<'_>, bytes: usize| watch.until_moved(|| Ok(bytes), |_| panic!("bytes are there"));
        let late = Watch::new(&is_stopped, Duration::ZERO);
        assert_eq!(read(&late, 1), Err(Lost::TimedOut));
        late.head_read();
        assert_eq!(read(&late, 1), Ok(1));
        // A large record brings many bytes before its first counts.
        let most = MOST_EMPTY_BYTES as usize;
        assert_eq!((read(&late, most - 1), read(&late, 1)), (Ok(most - 1), Ok(1)));
        assert_eq!(read(&late, 1), Err(Lost::TimedOut), "nothing of the body among them");
        late.moved(1);
        assert_eq!(read(&late, 1), Ok(1));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(read(&late, 1), Err(Lost::Cancelled));
        let broken = || Err(io::ErrorKind::ConnectionReset.into());
        assert_eq!(Watch::new(&|| false, LINK_HEAD_TIMEOUT).until_moved(broken, |_| Ok(true)), Err(Lost::Broken));
    }
}
