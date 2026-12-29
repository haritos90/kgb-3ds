//! Strict public HTTPS URL validation for core template sync.

use std::net::Ipv4Addr;

use crate::install::link::{Address, Own};
use crate::wrap::cache_fs::SyncError;

/// Maximum length of a base or core download URL.
pub const MAX_CORE_URL_BYTES: usize = 512;
/// Maximum length of a redirected HTTPS download hop.
pub const MAX_REDIRECT_URL_BYTES: usize = 4096;
const MAX_DECODE_PASSES: usize = 4;

/// Whether `url` is a strict public HTTPS core URL.
pub fn is_safe_core_url(url: &str) -> bool {
    validate_core_url(url, &Own::default()).is_ok()
}

/// Validates an HTTPS URL without query or fragment.
#[inline(never)]
#[optimize(size)]
pub(super) fn validate_core_url(url: &str, own: &Own) -> Result<Address, SyncError> {
    validate_https_url(url, own, MAX_CORE_URL_BYTES, false)
}

/// Validates a redirected HTTPS hop, permitting signed CDN queries.
#[inline(never)]
#[optimize(size)]
pub(super) fn validate_redirect_url(url: &str, own: &Own) -> Result<Address, SyncError> {
    validate_https_url(url, own, MAX_REDIRECT_URL_BYTES, true)
}

/// Normalizes a single trailing slash and validates a base URL.
#[inline(never)]
#[optimize(size)]
pub(super) fn normalize_base_url(raw: &str) -> Result<String, SyncError> {
    if raw.ends_with("//") {
        return Err(SyncError::InvalidUrl);
    }
    let trimmed = raw.strip_suffix('/').unwrap_or(raw);
    validate_core_url(trimmed, &Own::default())?;
    Ok(trimmed.to_string())
}

/// Joins a validated base URL and single safe file name.
#[inline(never)]
#[optimize(size)]
pub(super) fn join_core_url(base_url: &str, file_name: &str) -> Result<String, SyncError> {
    if !is_safe_file_segment(file_name) {
        return Err(SyncError::InvalidUrl);
    }
    let url = format!("{base_url}/{file_name}");
    validate_core_url(&url, &Own::default())?;
    Ok(url)
}

fn is_safe_file_segment(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes[0] != b'.'
        && !name.contains("..")
        && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

#[inline(never)]
#[optimize(size)]
fn validate_https_url(url: &str, own: &Own, max_len: usize, allow_query: bool) -> Result<Address, SyncError> {
    if !url.starts_with("https://") || url.len() > max_len || url.contains('#') {
        return Err(SyncError::InvalidUrl);
    }
    if !allow_query && url.contains('?') {
        return Err(SyncError::InvalidUrl);
    }
    let is_safe_ascii =
        url.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'<' | b'>' | b'"' | b'\'' | b'\\'));
    if !is_safe_ascii {
        return Err(SyncError::InvalidUrl);
    }
    let address = Address::parse(url).map_err(|_| SyncError::InvalidUrl)?;
    if !address.is_secure || !is_valid_host(&address.host) || is_non_public_host(&address, own) {
        return Err(SyncError::InvalidUrl);
    }
    if has_path_traversal(&address.path, allow_query) {
        return Err(SyncError::InvalidUrl);
    }
    Ok(address)
}

fn is_valid_host(host: &str) -> bool {
    !host.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && !host.contains("..")
}

const LOCAL_SUFFIXES: [&str; 5] = ["localhost", "local", "localdomain", "internal", "home.arpa"];

fn is_non_public_host(address: &Address, own: &Own) -> bool {
    let host = address.host.as_str();
    let is_local_name = LOCAL_SUFFIXES
        .iter()
        .any(|suffix| host == *suffix || host.strip_suffix(suffix).is_some_and(|prefix| prefix.ends_with('.')));
    address.is_console(own) || is_local_name || host.parse::<Ipv4Addr>().is_ok_and(is_non_public_ipv4)
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_ietf_protocol = octets[0] == 192 && octets[1] == 0 && octets[2] == 0;
    let is_cgnat = octets[0] == 100 && (64..=127).contains(&octets[1]);
    let is_bench = octets[0] == 198 && matches!(octets[1], 18 | 19);
    let is_reserved = octets[0] >= 240;
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_documentation()
        || octets[0] == 0
        || is_ietf_protocol
        || is_cgnat
        || is_bench
        || is_reserved
}

fn has_dot_segment(path: &str) -> bool {
    path.split(['/', '\\']).any(|segment| segment == ".." || segment == ".")
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Decodes one percent-encoding layer; rejects malformed escapes or controls.
fn percent_decode_once(text: &str) -> Result<Option<String>, ()> {
    let bytes = text.as_bytes();
    if !bytes.contains(&b'%') {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = bytes.get(i + 1).copied().and_then(hex_nibble).ok_or(())?;
            let lo = bytes.get(i + 2).copied().and_then(hex_nibble).ok_or(())?;
            let decoded = (hi << 4) | lo;
            if decoded == 0 || decoded.is_ascii_control() {
                return Err(());
            }
            out.push(decoded);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map(Some).map_err(|_| ())
}

fn has_raw_path_escape(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i + 2 < bytes.len() {
        if bytes[i] == b'%' {
            let pair = (bytes[i + 1].to_ascii_lowercase(), bytes[i + 2].to_ascii_lowercase());
            if matches!(pair, (b'0', b'0') | (b'2', b'5' | b'e' | b'f') | (b'5', b'c')) {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[inline(never)]
#[optimize(size)]
fn has_encoded_traversal(text: &str, block_path_chars: bool) -> bool {
    if !text.contains('%') {
        return false;
    }
    if block_path_chars && has_raw_path_escape(text) {
        return true;
    }
    let mut owned;
    let mut current = text;
    for _ in 0..MAX_DECODE_PASSES {
        let Ok(next) = percent_decode_once(current) else {
            return true;
        };
        let Some(decoded) = next else {
            return false;
        };
        if block_path_chars && (decoded.contains('\\') || has_dot_segment(&decoded)) {
            return true;
        }
        owned = decoded;
        current = &owned;
    }
    current.contains('%')
}

fn has_path_traversal(path_and_query: &str, allow_query: bool) -> bool {
    let (raw_path, query) = match path_and_query.split_once('?') {
        Some((path, query)) if allow_query => (path, Some(query)),
        Some(_) => return true,
        None => (path_and_query, None),
    };
    if has_dot_segment(raw_path) || has_encoded_traversal(raw_path, true) {
        return true;
    }
    query.is_some_and(|rest| has_encoded_traversal(rest, false))
}
