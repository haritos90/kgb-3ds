//! The host stand-in: a folder as card, console in memory.

#[expect(unsafe_code, reason = "host ffi wraps libc and fd calls")]
mod ffi;
mod fs;
mod install;
mod names;
mod shelf;
mod sites;
mod system;

pub use fs::HostFs;
pub use names::{DEFAULT_PATH_UNITS, Folding};
pub use shelf::{Making, Shelf, held};
pub use sites::{Served, Site, Sites};
pub use system::HostSystem;
