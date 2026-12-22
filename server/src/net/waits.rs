//! Every socket wait: its deadline and the named bounds.

use std::cell::Cell;
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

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
/// One link hop's wait for its whole head, as FBI's.
pub const LINK_HEAD_TIMEOUT: Duration = Duration::from_secs(100);
/// Waiting that a script's download may take per `SLOW_BYTES`.
pub const SLOW_TIMEOUT: Duration = Duration::from_mins(3);
/// Bytes a script's download must bring in that time.
pub const SLOW_BYTES: u64 = 3 * STALL_BYTES;
/// The longest a link's wait goes without a cancel check.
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

/// What a link's waits heed: cancel, head deadline, pace.
pub struct Watch<'a> {
    stop: &'a dyn Fn() -> bool,
    /// While the head is read; none after.
    head: Cell<Option<Deadline>>,
    pace: Option<Pace>,
}

impl<'a> Watch<'a> {
    /// A hop whose head must arrive within `limit`.
    pub fn new(stop: &'a dyn Fn() -> bool, limit: Duration) -> Watch<'a> {
        Watch { stop, head: Cell::new(Some(Deadline::after(limit))), pace: None }
    }

    /// Ends a body bringing under `least` per `window` waited.
    pub fn paced(self, window: Duration, least: u64) -> Watch<'a> {
        let pace = Pace { window, least, waited: Cell::default(), moved: Cell::default() };
        Watch { pace: Some(pace), ..self }
    }

    /// The head arrived; idle waits and pace bound the body.
    pub fn head_read(&self) {
        self.head.set(None);
        self.pace.iter().for_each(Pace::begin);
    }

    /// Counts bytes that arrived or left.
    pub fn moved(&self, bytes: usize) {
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

    /// Whether a cancel, late head or slow body ends it.
    pub fn check(&self) -> Waited {
        if (self.stop)() {
            Waited::Cancelled
        } else if self.head.get().is_some_and(Deadline::is_past) || self.pace.as_ref().is_some_and(Pace::is_slow) {
            Waited::TimedOut
        } else {
            Waited::Ready
        }
    }

    /// Asks `ready` in short slices until `until`, heeding the watch.
    pub fn wait(&self, until: Deadline, mut ready: impl FnMut(Deadline) -> io::Result<bool>) -> io::Result<Waited> {
        let until = self.head.get().map_or(until, |head| head.min(until));
        loop {
            match self.check() {
                Waited::Ready if until.is_past() => return Ok(Waited::TimedOut),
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
}

/// Waits with `ready` until `until`, heeding a given watch.
pub fn watched(
    watch: Option<&Watch<'_>>,
    until: Deadline,
    mut ready: impl FnMut(Deadline) -> io::Result<bool>,
) -> io::Result<Waited> {
    match watch {
        Some(watch) => watch.wait(until, ready),
        None if ready(until)? => Ok(Waited::Ready),
        None => Ok(Waited::TimedOut),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;

    #[test]
    fn a_deadline_counts_down_and_passes() {
        let soon = Deadline::after(Duration::from_millis(30));
        assert!(!soon.is_past() && soon.left() <= Duration::from_millis(30));
        assert!(Deadline::now().is_past() && Deadline::now() <= soon);
        assert!(!Deadline::after(Duration::MAX).is_past());
        std::thread::sleep(Duration::from_millis(31));
        assert!(soon.is_past() && soon.left().is_zero());
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_watched_wait_ends_at_the_head_deadline_or_soon_after_a_cancel() {
        // A socket that never becomes ready.
        let silent = |slice: Deadline| -> io::Result<bool> {
            std::thread::sleep(slice.left());
            Ok(false)
        };
        let stop = AtomicBool::new(false);
        let is_stopped = || stop.load(Ordering::Relaxed);
        let watch = Watch::new(&is_stopped, Duration::from_millis(100));
        let started = Instant::now();
        assert_eq!(watch.wait(Deadline::after(FETCH_TIMEOUT), silent).unwrap(), Waited::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        assert_eq!(watch.check(), Waited::TimedOut);
        watch.head_read();
        assert_eq!((watch.check(), watch.head()), (Waited::Ready, None));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                stop.store(true, Ordering::Relaxed);
            });
            let started = Instant::now();
            assert_eq!(watch.wait(Deadline::after(FETCH_TIMEOUT), silent).unwrap(), Waited::Cancelled);
            assert!(started.elapsed() < Duration::from_millis(100) + 2 * CANCEL_CHECK, "{:?}", started.elapsed());
        });
        assert_eq!(watched(None, Deadline::now(), |_| Ok(true)).unwrap(), Waited::Ready);
        assert_eq!(watched(None, Deadline::now(), |_| Ok(false)).unwrap(), Waited::TimedOut);
    }

    #[test]
    fn a_body_that_only_trickles_ends_and_a_steady_one_goes_on() {
        let never = || false;
        let (step, window) = (Duration::from_millis(5), Duration::from_millis(50));
        let arrives = |_: Deadline| -> io::Result<bool> {
            std::thread::sleep(step);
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
        std::thread::sleep(2 * window);
        assert_eq!(busy.check(), Waited::Ready);
        // What the head took is not the body's.
        let late = watch();
        let silent = |slice: Deadline| arrives(slice).map(|_| false);
        assert_eq!(late.wait(Deadline::after(2 * window), silent).unwrap(), Waited::TimedOut);
        late.head_read();
        assert_eq!(late.check(), Waited::Ready);
    }
}
