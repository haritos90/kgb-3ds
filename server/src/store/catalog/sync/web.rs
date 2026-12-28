//! `StoreFetcher` adapter backed by `platform::Internet::link`.

use std::io::{self, Read};
use std::net::Ipv4Addr;

use super::super::url::is_safe_https_url;
use super::{StoreFetcher, SyncError};
use crate::failure::Failure;
use crate::homebrew::fetch::FetchError;
use crate::install::link::{Address, Own};
use crate::net::waits::{LINK_HEAD_TIMEOUT, SLOW_BYTES, SLOW_TIMEOUT, Watch};
use crate::platform::{Answer, Internet, STATUS_OK, Said, System, Trust};

const MOST_REDIRECTS: usize = 5;
const MOST_HOP_BYTES: usize = 4_096;
const READ_CHUNK_BYTES: usize = 2_048;

/// Synchronous HTTPS fetcher backed by `platform::Internet::link`.
#[derive(Clone, Copy)]
pub struct WebFetcher<'a> {
    internet: &'a dyn Internet,
    own_ip: Option<Ipv4Addr>,
}

impl<'a> WebFetcher<'a> {
    /// Creates a fetcher using `internet` and optional console IP.
    pub fn new(internet: &'a dyn Internet, own_ip: Option<Ipv4Addr>) -> WebFetcher<'a> {
        WebFetcher { internet, own_ip }
    }

    /// Creates a fetcher from any `System` using its cached IP.
    pub fn from_system(system: &'a dyn System) -> WebFetcher<'a> {
        WebFetcher::new(system, system.cached_ip())
    }
}

impl StoreFetcher for WebFetcher<'_> {
    #[inline(never)]
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError> {
        let own = Own { ip: self.own_ip, name: None };
        let mut current = url.to_string();
        for hop in 0..=MOST_REDIRECTS {
            if stop() {
                return Err(SyncError::Cancelled);
            }
            let address = validate_hop(&current, &own, hop > 0)?;
            let outcome = fetch_one_hop(self.internet, &current, max_bytes, stop)?;
            match outcome {
                HopOutcome::Body(bytes) => return Ok(bytes),
                HopOutcome::Moved(location) => current = address.follow(&location),
            }
        }
        Err(SyncError::Network(Box::new(FetchError::Redirects)))
    }
}

enum HopOutcome {
    Moved(String),
    Body(Vec<u8>),
}

#[inline(never)]
fn validate_hop(url: &str, own: &Own, is_redirect: bool) -> Result<Address, SyncError> {
    if !is_redirect && !is_safe_https_url(url) {
        return Err(SyncError::UnsafeUrl);
    }
    if !url.starts_with("https://") || url.len() > MOST_HOP_BYTES || url.contains('#') {
        return Err(SyncError::UnsafeUrl);
    }
    let is_safe_ascii =
        url.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'<' | b'>' | b'"' | b'\'' | b'\\'));
    if !is_safe_ascii {
        return Err(SyncError::UnsafeUrl);
    }
    let address = Address::parse(url).map_err(|_| SyncError::UnsafeUrl)?;
    if !address.is_secure || !is_valid_host(&address.host) || is_non_public_host(&address, own) {
        return Err(SyncError::UnsafeUrl);
    }
    let raw_path = address.path.split('?').next().unwrap_or(&address.path);
    if has_path_traversal(raw_path) {
        return Err(SyncError::UnsafeUrl);
    }
    Ok(address)
}

fn is_valid_host(host: &str) -> bool {
    !host.is_empty() && !host.starts_with('.') && !host.ends_with('.') && !host.contains("..")
}

fn is_non_public_host(address: &Address, own: &Own) -> bool {
    if address.is_console(own) || address.host == "local" || address.host.strip_suffix(".local").is_some() {
        return true;
    }
    address.host.parse::<Ipv4Addr>().is_ok_and(is_non_public_ipv4)
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_cgnat = octets[0] == 100 && (64..=127).contains(&octets[1]);
    let is_bench = octets[0] == 198 && matches!(octets[1], 18 | 19);
    let is_reserved = octets[0] >= 240;
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || octets[0] == 0
        || is_cgnat
        || is_bench
        || is_reserved
}

fn has_path_traversal(raw_path: &str) -> bool {
    if raw_path.split(['/', '\\']).any(|segment| segment == ".." || segment == ".") {
        return true;
    }
    let bytes = raw_path.as_bytes();
    let mut i = 0usize;
    while i + 2 < bytes.len() {
        if bytes[i] == b'%' {
            let mut pos = i + 1;
            // Skip nested `%25` layers so double-encoded dots fail too.
            while pos + 3 < bytes.len() && bytes[pos] == b'2' && bytes[pos + 1] == b'5' {
                pos += 2;
            }
            if pos + 1 < bytes.len()
                && matches!((bytes[pos], bytes[pos + 1]), (b'2', b'e' | b'E' | b'f' | b'F') | (b'5', b'c' | b'C'))
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[inline(never)]
fn fetch_one_hop(
    internet: &dyn Internet,
    url: &str,
    max_bytes: usize,
    stop: &dyn Fn() -> bool,
) -> Result<HopOutcome, SyncError> {
    let watch = Watch::new(stop, LINK_HEAD_TIMEOUT).paced(SLOW_TIMEOUT, SLOW_BYTES);
    let mut moved: Option<String> = None;
    let mut taken: Option<Result<Vec<u8>, SyncError>> = None;
    let asked = internet.link(url, Trust::Public, None, &watch, &mut |answer| {
        match answer {
            Answer::Moved(location) => moved = Some(location),
            Answer::Body { said, .. } if said.status != STATUS_OK => {
                taken = Some(Err(SyncError::HttpStatus(said.status)));
            }
            Answer::Body { said, .. } if !is_identity(&said) => {
                taken = Some(Err(SyncError::Network(Box::new(FetchError::Lost(Failure::InvalidReply.into())))));
            }
            Answer::Body { length, body, .. } => {
                taken = Some(read_body_capped(body, length, max_bytes, stop));
            }
        }
        Ok(0)
    });
    if let Some(result) = taken {
        return result.map(HopOutcome::Body);
    }
    if let Err(err) = asked {
        return Err(map_io_fetch_error(&err));
    }
    moved.map(HopOutcome::Moved).ok_or_else(|| SyncError::Network(Box::new(FetchError::NoLocation)))
}

#[inline(never)]
fn read_body_capped(
    body: &mut dyn Read,
    length: Option<u64>,
    max_bytes: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, SyncError> {
    if stop() {
        return Err(SyncError::Cancelled);
    }
    if length.is_some_and(|stated| stated > max_bytes as u64) {
        return Err(SyncError::TooLarge);
    }
    let mut out = Vec::new();
    if let Some(stated) = length {
        let reserve = usize::try_from(stated).map_err(|_| SyncError::TooLarge)?;
        out.try_reserve_exact(reserve).map_err(|_| SyncError::TooLarge)?;
    }
    let mut chunk = vec![0u8; READ_CHUNK_BYTES];
    loop {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        match body.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                let next = out.len().checked_add(read).ok_or(SyncError::TooLarge)?;
                reserve_capped(&mut out, next, max_bytes)?;
                out.extend_from_slice(&chunk[..read]);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(map_io_fetch_error(&err)),
        }
    }
    Ok(out)
}

fn reserve_capped(out: &mut Vec<u8>, needed: usize, max_bytes: usize) -> Result<(), SyncError> {
    if needed > max_bytes {
        return Err(SyncError::TooLarge);
    }
    if needed > out.capacity() {
        let target = out.capacity().saturating_mul(2).max(needed).min(max_bytes);
        out.try_reserve_exact(target - out.len()).map_err(|_| SyncError::TooLarge)?;
    }
    Ok(())
}

fn is_identity(said: &Said) -> bool {
    !said.is_doubled && said.encoding.as_deref().is_none_or(|enc| enc.eq_ignore_ascii_case("identity"))
}

fn map_io_fetch_error(err: &io::Error) -> SyncError {
    FetchError::of_io(err).into()
}
