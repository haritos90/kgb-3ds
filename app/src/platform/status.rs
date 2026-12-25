//! Cached console status and lid state, sampled off-thread.

#[cfg(test)]
mod tests;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use server::lock::LockExt;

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

/// What a status sample does besides reading Wi-Fi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wants {
    pub reads_power: bool,
    /// Keeps other radio use off while the server runs.
    pub stays_connected: bool,
}

/// What the last reading of the lid said.
struct Lid {
    is_open: bool,
    /// When that reading began.
    began: Option<Instant>,
}

/// The last status and lid readings, and coming wishes.
pub struct StatusSampler {
    cached: Mutex<StatusSnapshot>,
    stamp: AtomicU32,
    wants: Mutex<Wants>,
    /// The next sample asks the system to join Wi-Fi.
    wants_connect: AtomicBool,
    lid: Mutex<Lid>,
}

impl Default for StatusSampler {
    fn default() -> StatusSampler {
        StatusSampler {
            cached: Mutex::default(),
            stamp: AtomicU32::new(0),
            wants: Mutex::default(),
            wants_connect: AtomicBool::new(false),
            lid: Mutex::new(Lid { is_open: true, began: None }),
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

    /// True unless the last probe saw it closed.
    pub fn is_lid_open(&self) -> bool {
        self.lid.locked().is_open
    }

    /// Whether it is open, by a reading begun since `at`.
    pub fn lid_since(&self, at: Instant) -> Option<bool> {
        let lid = self.lid.locked();
        lid.began.is_some_and(|began| began >= at).then_some(lid.is_open)
    }

    /// Notes what the next samples do.
    pub fn want(&self, wants: Wants) {
        *self.wants.locked() = wants;
    }

    /// The next sample asks the system to join Wi-Fi.
    pub fn want_connect(&self) {
        self.wants_connect.store(true, Ordering::Release);
    }

    /// Reads what is wanted; `read` hears whether to join Wi-Fi.
    pub fn sample(&self, read: impl FnOnce(Wants, bool, &StatusSnapshot) -> StatusSnapshot) {
        let wants = *self.wants.locked();
        let next = read(wants, self.wants_connect.swap(false, Ordering::AcqRel), &self.snapshot());
        *self.cached.locked() = next;
        self.stamp.fetch_add(1, Ordering::Release);
    }

    /// Reads the lid at `now`; true says open.
    pub fn sample_lid(&self, now: Instant, probe: impl FnOnce() -> bool) {
        let is_open = probe();
        *self.lid.locked() = Lid { is_open, began: Some(now) };
    }
}
