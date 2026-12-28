//! Strict public HTTPS URL validation for catalog media and templates.

use std::net::Ipv4Addr;

use crate::install::link::{Address, Own};

const MAX_URL_LEN: usize = 512;

/// Whether `url` is a safe public HTTPS link.
#[optimize(size)]
#[inline(never)]
pub(crate) fn is_safe_https_url(url: &str) -> bool {
    parse_safe_https(url, MAX_URL_LEN, &Own::default(), true).is_some()
}

/// Validates and parses a public HTTPS URL within `max_len`.
#[optimize(size)]
#[inline(never)]
pub(crate) fn parse_safe_https(url: &str, max_len: usize, own: &Own, check_query: bool) -> Option<Address> {
    if !url.starts_with("https://") || url.len() > max_len || url.contains('#') {
        return None;
    }
    let is_safe_ascii =
        url.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'<' | b'>' | b'"' | b'\'' | b'\\'));
    if !is_safe_ascii {
        return None;
    }
    let address = Address::parse(url).ok()?;
    if !address.is_secure || !is_valid_host(&address.host) || is_non_public_host(&address, own) {
        return None;
    }
    let checked =
        if check_query { address.path.as_str() } else { address.path.split('?').next().unwrap_or(&address.path) };
    if has_path_traversal(checked) {
        return None;
    }
    Some(address)
}

#[optimize(size)]
fn is_valid_host(host: &str) -> bool {
    !host.is_empty() && !host.starts_with('.') && !host.ends_with('.') && !host.contains("..")
}

#[optimize(size)]
fn is_non_public_host(address: &Address, own: &Own) -> bool {
    if address.is_console(own) || address.host == "local" || address.host.strip_suffix(".local").is_some() {
        return true;
    }
    address.host.parse::<Ipv4Addr>().is_ok_and(is_non_public_ipv4)
}

#[optimize(size)]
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

#[optimize(size)]
fn has_path_traversal(path_and_query: &str) -> bool {
    let raw_path = path_and_query.split('?').next().unwrap_or(path_and_query);
    if raw_path.split(['/', '\\']).any(|segment| segment == ".." || segment == ".") {
        return true;
    }
    has_encoded_traversal(path_and_query)
}

#[optimize(size)]
fn has_encoded_traversal(text: &str) -> bool {
    let bytes = text.as_bytes();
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
