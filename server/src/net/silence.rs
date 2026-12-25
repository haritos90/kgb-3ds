//! Devices that connected to one listener and said nothing.

use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Instant;

use super::waits::SILENCE_LAPSE;
use crate::lock::LockExt;

/// The silent clients of one listener.
#[derive(Default)]
pub struct Silence(Mutex<Silent>);

#[derive(Default)]
struct Silent {
    /// The last silent device, and when it was noted.
    last: Option<(IpAddr, Instant)>,
    /// When the device before that one is forgotten.
    shared_until: Option<Instant>,
}

impl Silence {
    /// Notes that `peer` stayed connected and sent nothing.
    pub fn note(&self, peer: IpAddr, now: Instant) {
        let mut silent = self.0.locked();
        if let Some((_, noted)) = silent.last.filter(|(other, _)| *other != peer) {
            silent.shared_until = Some(noted + SILENCE_LAPSE);
        }
        silent.last = Some((peer, now));
    }

    /// The device noted last.
    #[cfg(test)]
    pub fn last(&self) -> Option<IpAddr> {
        self.0.locked().last.map(|(peer, _)| peer)
    }

    /// Whether two devices share it lately: one may be idle.
    pub fn is_shared(&self, now: Instant) -> bool {
        self.0.locked().shared_until.is_some_and(|until| now < until)
    }
}
