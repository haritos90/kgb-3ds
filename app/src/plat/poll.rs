//! One thread polls every socket that waits.

use std::ffi::c_int;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use server::lock::{CondvarExt, LockExt};
use server::net::waits::Deadline;

pub const IN: c_int = libc::POLLIN;
/// libctru's `poll.h` value; libc's horizon `POLLOUT` is 0x08.
pub const OUT: c_int = 0x10;

/// Empty polls before the pause grows.
const BUSY_POLLS: u32 = 50;
const IDLE_PAUSE: Duration = Duration::from_millis(8);
/// The pause while only idle sockets wait.
const LISTEN_PAUSE: Duration = Duration::from_millis(100);

/// Where one thread sleeps until its socket is ready.
#[derive(Default)]
struct Waiter {
    is_ready: Mutex<bool>,
    signal: Condvar,
}

impl Waiter {
    fn wake(&self) {
        *self.is_ready.locked() = true;
        self.signal.notify_one();
    }
}

/// A socket that waits, and who waits for it.
#[derive(Clone)]
struct Entry {
    fd: c_int,
    events: c_int,
    waiter: Arc<Waiter>,
    /// An idle wait ends once this is set.
    stop: Option<Arc<AtomicBool>>,
}

impl Entry {
    /// Whether it may be heard late.
    fn is_idle(&self) -> bool {
        self.stop.is_some()
    }

    fn is_stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| stop.load(Ordering::Acquire))
    }
}

#[derive(Default)]
struct Lists {
    waiting: Vec<Entry>,
    /// Waiters free for the next wait.
    spare: Vec<Arc<Waiter>>,
}

/// One thread polls for all sockets.
#[derive(Default)]
pub struct Poller {
    lists: Mutex<Lists>,
    wake: Condvar,
    /// Held from reading the list until waiters are woken.
    polling: Mutex<()>,
    /// The rest between polls while sockets are busy.
    busy_rest_us: AtomicU32,
}

/// Whether `fd` reports any of `events` now.
fn is_ready_now(fd: c_int, events: c_int) -> io::Result<bool> {
    let mut one = libc::pollfd { fd, events, revents: 0 };
    // SAFETY: one live entry, polled with a zero timeout.
    match unsafe { libc::poll(&raw mut one, 1, 0) } {
        failed if failed < 0 => Err(io::Error::last_os_error()),
        _ => Ok(one.revents != 0),
    }
}

/// Whether `entry`'s socket is ready or broken, asked alone.
fn is_ready_alone(entry: &Entry) -> bool {
    is_ready_now(entry.fd, entry.events).unwrap_or(true)
}

impl Poller {
    pub fn rest(&self, busy_us: u32) {
        self.busy_rest_us.store(busy_us, Ordering::Relaxed);
    }

    /// Waits for `fd`; an idle wait passes its stop flag.
    pub fn wait(&self, fd: c_int, events: c_int, until: Deadline, stop: Option<Arc<AtomicBool>>) -> bool {
        let waiter = {
            let mut lists = self.lists.locked();
            let waiter = lists.spare.pop().unwrap_or_default();
            *waiter.is_ready.locked() = false;
            lists.waiting.push(Entry { fd, events, waiter: waiter.clone(), stop });
            waiter
        };
        self.wake.notify_one();
        let mut ready = waiter.is_ready.locked();
        while !*ready {
            let left = until.left();
            if left.is_zero() {
                break;
            }
            ready = waiter.signal.wait_timeout_locked(ready, left);
        }
        let mut is_ready = *ready;
        drop(ready);
        if !is_ready {
            let mut lists = self.lists.locked();
            let listed = lists.waiting.len();
            lists.waiting.retain(|entry| !Arc::ptr_eq(&entry.waiter, &waiter));
            // Taken off already: the poller woke it.
            is_ready = lists.waiting.len() == listed;
            drop(lists);
            // A poll that began with this descriptor ends first.
            drop(self.polling.locked());
        }
        self.lists.locked().spare.push(waiter);
        is_ready
    }

    pub fn run(&self) {
        let (mut snapshot, mut fds, mut fired) = (Vec::new(), Vec::new(), Vec::new());
        let mut idle = 0u32;
        loop {
            {
                let mut lists = self.lists.locked();
                while lists.waiting.is_empty() {
                    lists = self.wake.wait_locked(lists);
                    idle = 0;
                }
            }
            let polling = self.polling.locked();
            snapshot.clear();
            snapshot.extend_from_slice(&self.lists.locked().waiting);
            fds.clear();
            fds.extend(snapshot.iter().map(|entry| libc::pollfd { fd: entry.fd, events: entry.events, revents: 0 }));
            let count = fds.len() as libc::nfds_t;
            // SAFETY: `fds` holds `count` live entries.
            let code = if fds.is_empty() { 0 } else { unsafe { libc::poll(fds.as_mut_ptr(), count, 0) } };
            fired.clear();
            if code >= 0 {
                let is_fired = |(entry, fd): (&Entry, &libc::pollfd)| fd.revents != 0 || entry.is_stopped();
                fired.extend(
                    snapshot.iter().zip(&fds).enumerate().filter(|(_, pair)| is_fired(*pair)).map(|(at, _)| at),
                );
            } else {
                // One bad descriptor fails the batch; find it alone.
                let is_fired = |entry: &Entry| is_ready_alone(entry) || entry.is_stopped();
                fired.extend(snapshot.iter().enumerate().filter(|(_, entry)| is_fired(entry)).map(|(at, _)| at));
            }
            let mut lists = self.lists.locked();
            if !fired.is_empty() {
                for waiter in fired.iter().map(|at| &snapshot[*at].waiter) {
                    if let Some(at) = lists.waiting.iter().position(|entry| Arc::ptr_eq(&entry.waiter, waiter)) {
                        lists.waiting.swap_remove(at);
                        waiter.wake();
                    }
                }
                drop(lists);
                drop(polling);
                // An idle socket's news keeps the slow pace.
                if fired.iter().any(|at| !snapshot[*at].is_idle()) {
                    idle = 0;
                }
                continue;
            }
            drop(polling);
            idle = idle.saturating_add(1);
            let pause = if lists.waiting.iter().all(Entry::is_idle) {
                LISTEN_PAUSE
            } else if idle < BUSY_POLLS {
                Duration::from_micros(u64::from(self.busy_rest_us.load(Ordering::Relaxed)))
            } else {
                IDLE_PAUSE
            };
            let listed = lists.waiting.len();
            // Readiness alone resets the backoff.
            drop(self.wake.wait_timeout_while_locked(lists, pause, |lists| lists.waiting.len() == listed));
        }
    }
}
