//! Names and HTTP from the network.

use std::io::{self, Read};
use std::net::SocketAddrV4;
use std::time::Duration;

use crate::net::waits::Watch;

/// How far a fetch trusts the server's certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// The app's signature proves what is read: checked, only logged.
    Proven,
    /// Nothing else vouches for what is read: it must check.
    Public,
    /// Nothing is checked, as for links another device sends.
    Unchecked,
}

/// What a body's head says beyond its framing, as written.
pub const STATUS_OK: u16 = 200;
/// The rest of a file, as a `Range` asked.
pub const STATUS_PARTIAL: u16 = 206;
/// A `Range` past the file's end.
pub const STATUS_PAST_END: u16 = 416;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub status: u16,
    pub tag: Option<String>,
    pub modified: Option<String>,
    /// The `Date` the site stamped its answer with.
    pub date: Option<String>,
    pub range: Option<String>,
    pub encoding: Option<String>,
    /// One of the above came twice, differing.
    pub is_doubled: bool,
}

/// The rest of a file: from `from`, while `validator` holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rest {
    pub from: u64,
    /// For `If-Range`, as the site wrote it.
    pub validator: String,
}

/// What one GET of a link answered.
pub enum Answer<'a> {
    /// A redirect, to this address as the site wrote it.
    Moved(String),
    /// The body as it arrives, and its stated length.
    Body { length: Option<u64>, body: &'a mut dyn Read, said: Said },
}

pub trait Internet: Send + Sync {
    /// GETs an https `url` as `trust` asks, into `read`.
    fn fetch(
        &self,
        _url: &str,
        _trust: Trust,
        _read: &mut dyn FnMut(&mut dyn Read) -> io::Result<u64>,
    ) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Times one handshake to `url`'s host, checked as `trust` asks.
    fn handshake(&self, _url: &str, _trust: Trust) -> io::Result<Duration> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// One GET of a link, checked by `trust`, heeding `watch`.
    fn link(
        &self,
        _url: &str,
        _trust: Trust,
        _rest: Option<&Rest>,
        _watch: &Watch<'_>,
        _take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The network's DNS servers.
    fn dns_servers(&self) -> Vec<SocketAddrV4> {
        Vec::new()
    }
}
