//! Cached console status and lid state, sampled off-thread.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::lock::LockExt;
use server::platform::{Threads, Worker};

use super::Battery;

/// Cached Wi-Fi, address, battery and heat readings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub has_wifi: bool,
    pub ip: String,
    pub network: Option<String>,
    pub battery: Battery,
    pub heat: Option<i8>,
    /// True when the snapshot refreshed power readings.
    pub has_power: bool,
}

impl Default for StatusSnapshot {
    fn default() -> StatusSnapshot {
        StatusSnapshot {
            has_wifi: true,
            ip: String::new(),
            network: None,
            battery: Battery::default(),
            heat: None,
            has_power: false,
        }
    }
}

/// Releases `working` even if a status job panics.
struct Busy(Arc<StatusSampler>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.working.store(false, Ordering::Release);
    }
}

/// Releases `lid_working` even if a lid probe panics.
struct LidBusy(Arc<StatusSampler>);

impl Drop for LidBusy {
    fn drop(&mut self) {
        self.0.lid_working.store(false, Ordering::Release);
    }
}

/// Advances generation bits and sets bit 0 open state.
fn pack_lid(current: u32, open: bool) -> u32 {
    (current.wrapping_add(2) & !1) | u32::from(open)
}

/// Coalesces background status and lid reads onto workers.
pub struct StatusSampler {
    cached: Mutex<StatusSnapshot>,
    working: AtomicBool,
    stamp: AtomicU32,
    /// Bit 0 is lid open; bits 1..=31 are generation.
    lid_state: AtomicU32,
    lid_working: AtomicBool,
}

impl Default for StatusSampler {
    fn default() -> StatusSampler {
        StatusSampler {
            cached: Mutex::default(),
            working: AtomicBool::new(false),
            stamp: AtomicU32::new(0),
            lid_state: AtomicU32::new(1),
            lid_working: AtomicBool::new(false),
        }
    }
}

impl StatusSampler {
    /// The latest cached snapshot, without blocking on IPC.
    pub fn snapshot(&self) -> StatusSnapshot {
        self.cached.locked().clone()
    }

    /// The latest cached IP address.
    pub fn ip(&self) -> String {
        self.cached.locked().ip.clone()
    }

    /// The latest cached battery state.
    pub fn battery(&self) -> Battery {
        self.cached.locked().battery
    }

    /// Returns the snapshot when a newer sample completed.
    pub fn take_if_newer(&self, seen: u32) -> Option<(u32, StatusSnapshot)> {
        let stamp = self.stamp.load(Ordering::Acquire);
        (stamp != seen).then(|| (stamp, self.snapshot()))
    }

    /// True while a background status sample is in flight.
    pub fn is_busy(&self) -> bool {
        self.working.load(Ordering::Acquire)
    }

    /// True unless the last probe saw it closed.
    pub fn is_lid_open(&self) -> bool {
        self.lid_state.load(Ordering::Acquire) & 1 != 0
    }

    /// Reads lid synchronously, updating cache; none on IPC failure.
    pub fn refresh_lid_now(&self, read: impl FnOnce() -> Option<bool>) -> Option<bool> {
        let open = read()?;
        self.lid_state.try_update(Ordering::AcqRel, Ordering::Acquire, |cur| Some(pack_lid(cur, open))).ok();
        Some(open)
    }

    /// Starts one background status sample; false if busy.
    pub fn poll(
        self: &Arc<Self>,
        threads: &dyn Threads,
        read: impl FnOnce(&StatusSnapshot) -> StatusSnapshot + Send + 'static,
        on_done: impl FnOnce() + Send + 'static,
    ) -> bool {
        if self.working.swap(true, Ordering::AcqRel) {
            return false;
        }
        let guard = Busy(self.clone());
        let work = Box::new(move || {
            let guard = guard;
            let prior = guard.0.snapshot();
            let next = read(&prior);
            *guard.0.cached.locked() = next;
            guard.0.stamp.fetch_add(1, Ordering::Release);
            drop(guard);
            on_done();
        });
        threads.spawn(Worker::Lane, work).is_ok()
    }

    /// Starts one background lid probe; false if busy.
    pub fn poll_lid(self: &Arc<Self>, threads: &dyn Threads, probe: impl FnOnce() -> bool + Send + 'static) -> bool {
        if self.lid_working.swap(true, Ordering::AcqRel) {
            return false;
        }
        let seen = self.lid_state.load(Ordering::Acquire);
        let guard = LidBusy(self.clone());
        let work = Box::new(move || {
            let guard = guard;
            let open = probe();
            guard.0.lid_state.compare_exchange(seen, pack_lid(seen, open), Ordering::AcqRel, Ordering::Acquire).ok();
        });
        threads.spawn(Worker::Lane, work).is_ok()
    }
}
