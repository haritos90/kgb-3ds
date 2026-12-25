//! Cached console status and lid state, sampled off-thread.

#[cfg(test)]
mod tests;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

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

/// Advances generation bits and sets bit 0 open state.
fn pack_lid(current: u32, open: bool) -> u32 {
    (current.wrapping_add(2) & !1) | u32::from(open)
}

/// The last status and lid readings, and coming wishes.
pub struct StatusSampler {
    cached: Mutex<StatusSnapshot>,
    stamp: AtomicU32,
    wants: Mutex<Wants>,
    /// The next sample asks the system to join Wi-Fi.
    wants_connect: AtomicBool,
    /// Bit 0 is lid open; bits 1..=31 are generation.
    lid_state: AtomicU32,
}

impl Default for StatusSampler {
    fn default() -> StatusSampler {
        StatusSampler {
            cached: Mutex::default(),
            stamp: AtomicU32::new(0),
            wants: Mutex::default(),
            wants_connect: AtomicBool::new(false),
            lid_state: AtomicU32::new(1),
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
        self.lid_state.load(Ordering::Acquire) & 1 != 0
    }

    /// Reads lid synchronously, updating cache; none on IPC failure.
    pub fn refresh_lid_now(&self, read: impl FnOnce() -> Option<bool>) -> Option<bool> {
        let open = read()?;
        self.lid_state.try_update(Ordering::AcqRel, Ordering::Acquire, |cur| Some(pack_lid(cur, open))).ok();
        Some(open)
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

    /// Reads the lid; a newer synchronous read stands.
    pub fn sample_lid(&self, probe: impl FnOnce() -> bool) {
        let seen = self.lid_state.load(Ordering::Acquire);
        let open = probe();
        self.lid_state.compare_exchange(seen, pack_lid(seen, open), Ordering::AcqRel, Ordering::Acquire).ok();
    }
}
