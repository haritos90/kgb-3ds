//! HTTP/1.1: requests and replies.

mod condition;
mod connection;
pub(crate) mod framing;
pub mod media;
mod reply;
mod request;
mod socket;
mod wire;

pub use condition::{Validators, etag};
pub use connection::{Arrival, Connection, Deadlines};
pub use reply::{Out, Reply, Status};
pub use request::{Method, Request};
pub use socket::{READ_WAITS, READS, Tally, WRITE_WAITS, WRITES};

/// The fields of every JSON reply.
pub const JSON_HEADERS: [(&str, &str); 2] = [("Content-Type", media::JSON_TYPE), ("Cache-Control", "no-store")];
