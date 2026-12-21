//! Host names against a certificate's DNS names.

use super::cursor::{Cursor, IMPLICIT_2};
use super::refusal::Refusal;

/// A GeneralName holding a DNS name.
const DNS_NAME: u8 = IMPLICIT_2;
const HOST_BYTES_MAX: usize = 253;
const LABEL_BYTES_MAX: usize = 63;
/// A whole leftmost label that stands for any one label.
const WILDCARD: &[u8] = b"*.";
const DOT: u8 = b'.';

/// Whether the alternative names cover `host`; no common-name fallback.
#[optimize(size)]
pub(super) fn check(names: Option<&[u8]>, host: &str) -> Result<(), Refusal> {
    let host = host.as_bytes();
    let is_covered = is_host_name(host) && names.is_some_and(|names| dns_names(names).any(|name| covers(name, host)));
    if is_covered { Ok(()) } else { Err(Refusal::WrongName) }
}

#[optimize(size)]
fn dns_names(names: &[u8]) -> impl Iterator<Item = &[u8]> {
    let elements = Cursor::new(names).into_iter().flatten().map_while(Result::ok);
    elements.filter(|name| name.tag == DNS_NAME).map(|name| name.value)
}

/// Whether `pattern`, one DNS name, covers `host`.
#[optimize(size)]
fn covers(pattern: &[u8], host: &[u8]) -> bool {
    match pattern.strip_prefix(WILDCARD) {
        Some(base) => {
            let rest = host.iter().position(|byte| *byte == DOT).and_then(|at| host.get(at + 1..));
            base.contains(&DOT) && rest.is_some_and(|rest| rest.eq_ignore_ascii_case(base))
        }
        None => pattern.eq_ignore_ascii_case(host),
    }
}

/// Whether `host` is an ASCII DNS name, not an address.
#[optimize(size)]
fn is_host_name(host: &[u8]) -> bool {
    let is_label = |label: &[u8]| {
        let is_letter = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'-';
        (1..=LABEL_BYTES_MAX).contains(&label.len()) && label.iter().all(is_letter)
    };
    let top = host.rsplit(|byte| *byte == DOT).next().unwrap_or_default();
    host.len() <= HOST_BYTES_MAX
        && host.split(|byte| *byte == DOT).all(is_label)
        && top.iter().any(u8::is_ascii_alphabetic)
}
