//! A link as shown and logged, whatever was typed.

use std::borrow::Cow;
use std::net::Ipv4Addr;

use super::address::{Address, host_and_port, is_host_letter, scheme_of};

/// Stands for what may hold a password.
const HIDDEN: &str = "***";
/// `@` and `:`, plain, full-width and small, each also percent-encoded.
const ATS: [&str; 6] = ["@", "%40", "\u{ff20}", "%ef%bc%a0", "\u{fe6b}", "%ef%b9%ab"];
const COLONS: [&str; 6] = [":", "%3a", "\u{ff1a}", "%ef%bc%9a", "\u{fe55}", "%ef%b9%95"];

/// `?` and `#`, plain, full-width and small, and `%3F`.
const ENDS: [&str; 7] = ["?", "#", "%3f", "\u{ff1f}", "\u{fe56}", "\u{ff03}", "\u{fe5f}"];
/// These also stand in names: they count before a `name=`.
const MAYBE_ENDS: [&str; 11] = [
    "&",
    "\u{ff06}",
    "\u{fe60}",
    "%26",
    "%ef%bc%86",
    "%ef%b9%a0",
    "%23",
    "%ef%bc%83",
    "%ef%b9%9f",
    "%ef%bc%9f",
    "%ef%b9%96",
];
const EQUALS: [&str; 6] = ["=", "%3d", "\u{ff1d}", "\u{fe66}", "%ef%bc%9d", "%ef%b9%a6"];

/// `link` without query and fragment, as its record keeps it.
pub(super) fn bare(link: &str) -> &str {
    link.split(['?', '#']).next().unwrap_or(link)
}

/// `link` up to its query, a mistyped one too.
fn readable(link: &str) -> &str {
    let text = link.to_ascii_lowercase();
    let first = |text: &str, marks: &[&str]| marks.iter().filter_map(|mark| text.find(mark)).min();
    let mut start = 0;
    let named = text.split('/').find_map(|part| {
        let equals = EQUALS.iter().filter_map(|equals| part.rfind(equals)).max();
        let at = equals.and_then(|equals| first(&part[..equals], &MAYBE_ENDS)).map(|at| start + at);
        start += part.len() + 1;
        at
    });
    &link[..first(&text, &ENDS).into_iter().chain(named).min().unwrap_or(link.len())]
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

/// Where a password without an `@` may begin in `text`.
fn password_at(text: &str) -> Option<usize> {
    let first = text.split([':', '/']).next().unwrap_or_default();
    let after = text.strip_prefix(first).filter(|_| is_scheme(first));
    let typed = after.map_or(text, |after| after.strip_prefix(':').unwrap_or(after)).trim_start_matches('/');
    let authority = authority_of(typed);
    if let Ok((host, _)) = host_and_port(authority, 0) {
        // After a mistyped scheme a port may be a password.
        let is_password = if host.contains('.') {
            has_colon(&typed[authority.len()..])
        } else {
            has_colon(typed) || typed.contains('%')
        };
        if typed.len() == text.len() || !is_password {
            return None;
        }
    }
    let (at, letter) = typed.char_indices().find(|(_, letter)| !is_host_letter(*letter))?;
    Some(text.len() - typed.len() + at + letter.len_utf8())
}

/// `link`'s scheme with its slashes, and what follows.
fn parts(link: &str) -> (&str, &str) {
    link.split_at(scheme_of(link).map_or(0, |scheme| scheme.len() + "://".len()))
}

/// `link` without credentials, query, fragment or a possible password.
#[optimize(size)]
pub fn logged(link: &str) -> Cow<'_, str> {
    let (scheme, rest) = parts(link);
    // A mark inside the host proves no query.
    let (whole, plain) = (bare(rest), readable(rest));
    let authority = authority_of(whole);
    let Some((at, after)) = last_at(rest) else {
        return match password_at(whole) {
            Some(end) => Cow::Owned(format!("{scheme}{}{HIDDEN}", &whole[..end])),
            None => Cow::Borrowed(&link[..scheme.len() + plain.len()]),
        };
    };
    let is_past_host = at >= authority.len();
    if is_past_host && is_in_path(authority, &plain[..at.min(plain.len())]) {
        return Cow::Borrowed(&link[..scheme.len() + plain.len()]);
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
fn hides_file(link: &str) -> bool {
    logged(link).trim_end_matches('/').rsplit('/').next().is_some_and(|last| last.contains(HIDDEN))
}

/// The file `link` names, unless its name stays hidden.
pub fn shown_file(link: &str) -> Option<String> {
    Address::parse(readable(link)).ok()?.file_name().filter(|_| !hides_file(link))
}

/// `link`'s last part as typed, unless that stays hidden.
pub fn last_part(link: &str) -> String {
    let address = Address::parse(readable(link)).ok().filter(|_| !hides_file(link));
    let path = address.map_or_default(|address| address.path);
    path.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string()
}

/// The host `link` asks, unless a token may start there.
pub fn shown_host(link: &str) -> Option<String> {
    let host = Address::parse(link).ok()?.host;
    let (_, rest) = parts(link);
    // After a user name there would be a colon.
    let is_token = |at: usize| !host.contains('.') && !is_scheme(&host) && !has_colon(&rest[..at]);
    let is_hidden = last_at(rest).is_some_and(|(at, _)| is_token(at));
    Some(if is_hidden { HIDDEN.into() } else { host })
}

/// The site of `link`, as `logged` leaves it.
pub fn shown_site(link: &str) -> Option<String> {
    let host = shown_host(link)?;
    Some(if host == HIDDEN { authority_of(parts(&logged(link)).1).to_string() } else { host })
}

/// `shown_site`, or the host asked where that says nothing.
pub fn asked_site(link: &str) -> Option<String> {
    let site = shown_site(link)?;
    if site == HIDDEN { Address::parse(link).ok().map(|address| address.host) } else { Some(site) }
}

#[cfg(test)]
mod tests;
