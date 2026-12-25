//! Devices that connected to one listener and said nothing.

use std::net::IpAddr;
use std::sync::Mutex;

use crate::lock::LockExt;

/// The silent clients of one listener.
#[derive(Default)]
pub struct Silence(Mutex<Silent>);

#[derive(Default)]
struct Silent {
    last: Option<IpAddr>,
    has_two: bool,
}

impl Silence {
    /// Notes that `peer` stayed connected and sent nothing.
    pub fn note(&self, peer: IpAddr) {
        let mut silent = self.0.locked();
        silent.has_two |= silent.last.is_some_and(|other| other != peer);
        silent.last = Some(peer);
    }

    /// Whether two devices share it: one alone may be idle.
    pub fn is_shared(&self) -> bool {
        self.0.locked().has_two
    }
}
