//! A link as shown and logged, whatever was typed.

use std::borrow::Cow;
use std::net::Ipv4Addr;

use super::address::{Address, host_and_port, is_host_letter, scheme_of};

/// Stands for what may hold a password.
const HIDDEN: &str = "***";
/// `@` and `:`, plain, full-width and small, each also percent-encoded.
const ATS: [&str; 6] = ["@", "%40", "\u{ff20}", "%ef%bc%a0", "\u{fe6b}", "%ef%b9%ab"];
const COLONS: [&str; 6] = [":", "%3a", "\u{ff1a}", "%ef%bc%9a", "\u{fe55}", "%ef%b9%95"];

/// `link` without its query and fragment.
pub(super) fn bare(link: &str) -> &str {
    link.split(['?', '#']).next().unwrap_or(link)
}

/// Whether `name` is a scheme, typed where a host belongs.
fn is_scheme(name: &str) -> bool {
    ["http", "https"].iter().any(|scheme| name.eq_ignore_ascii_case(scheme))
}

fn has_colon(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    COLONS.iter().any(|colon| text.contains(colon))
}

/// What of `text` stands before the first slash.
fn authority_of(text: &str) -> &str {
    text.split('/').next().unwrap_or_default()
}

/// Where the last `@` of `text` starts and ends.
fn last_at(text: &str) -> Option<(usize, usize)> {
    let text = text.to_ascii_lowercase();
    ATS.iter().filter_map(|at| text.rfind(at).map(|start| (start, start + at.len()))).max()
}

/// Whether the `@` after `before` can end no password.
fn is_in_path(authority: &str, before: &str) -> bool {
    let Ok((host, _)) = host_and_port(authority, 0) else { return false };
    // A numeric address is no user name; a port follows.
    let from = if host.parse::<Ipv4Addr>().is_ok() { authority.len() } else { 0 };
    // Without a dot: perhaps a mistyped scheme, or a token.
    host.contains('.') && !has_colon(&before[from..])
}

/// Where a password without an `@` may begin in `plain`.
fn password_at(plain: &str) -> Option<usize> {
    let first = plain.split([':', '/']).next().unwrap_or_default();
    let after = plain.strip_prefix(first).filter(|_| is_scheme(first));
    let typed = after.map_or(plain, |after| after.strip_prefix(':').unwrap_or(after)).trim_start_matches('/');
    if host_and_port(authority_of(typed), 0).is_ok() {
        return None;
    }
    let (at, letter) = typed.char_indices().find(|(_, letter)| !is_host_letter(*letter))?;
    Some(plain.len() - typed.len() + at + letter.len_utf8())
}

/// `link` without credentials, query, fragment or a possible password.
#[optimize(size)]
pub fn logged(link: &str) -> Cow<'_, str> {
    let (scheme, rest) = link.split_at(scheme_of(link).map_or(0, |scheme| scheme.len() + "://".len()));
    let plain = bare(rest);
    let authority = authority_of(plain);
    let Some((at, after)) = last_at(rest) else {
        return match password_at(plain) {
            Some(end) => Cow::Owned(format!("{scheme}{}{HIDDEN}", &plain[..end])),
            None => Cow::Borrowed(bare(link)),
        };
    };
    let is_past_host = at >= authority.len();
    if is_past_host && is_in_path(authority, &plain[..at.min(plain.len())]) {
        return Cow::Borrowed(bare(link));
    }
    // In a query, or before no host, it proves nothing.
    let host = plain.get(after..).filter(|host| host_and_port(authority_of(host), 0).is_ok());
    Cow::Owned(match host {
        Some(host) if is_past_host => format!("{scheme}{HIDDEN}@{host}"),
        Some(host) => format!("{scheme}{host}"),
        None => format!("{scheme}{HIDDEN}"),
    })
}

/// Whether `logged` hides the last part of `link`'s path.
pub fn hides_file(link: &str) -> bool {
    logged(link).trim_end_matches('/').rsplit('/').next().is_some_and(|last| last.contains(HIDDEN))
}

/// The file `link` names, unless its name stays hidden.
pub fn shown_file(link: &str) -> Option<String> {
    Address::parse(link).ok()?.file_name().filter(|_| !hides_file(link))
}

#[cfg(test)]
mod tests;
