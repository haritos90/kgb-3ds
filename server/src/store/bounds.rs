//! The most one script run may take, all steps together.

/// Files from its archives, so their paths fit the memory.
pub const FILES: usize = 20_000;
/// Bytes fetched and unpacked, so no run fills the card.
pub const BYTES: u64 = 8 << 30;
/// Looks at names' letters, so no pattern runs for hours.
pub const LOOKS: u32 = 50_000_000;
/// The slowest download, so no server holds up the queue.
pub use crate::net::waits::{SLOW_BYTES, SLOW_TIMEOUT};
