//! Where a request comes from: this console's page, or elsewhere.

use std::net::IpAddr;

use crate::failure::{Failure, Fault, Result};
use crate::http::{Method, Request};

/// The suffix of names only this network answers for.
const LOCAL_SUFFIX: &str = ".local";
const LOOPBACK_NAME: &str = "localhost";
/// The origin a browser will not name.
const NO_ORIGIN: &str = "null";
/// `Sec-Fetch-Site` values of a request another site started.
const OTHER_SITES: [&str; 2] = ["cross-site", "same-site"];
const NAVIGATION: &str = "navigate";
/// The port a plain address stands for.
const DEFAULT_PORT: &str = ":80";

/// An authority's name, without its port or brackets.
pub(crate) fn name(authority: &str) -> &str {
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().unwrap_or_default();
    }
    let is_port = |port: &str| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    authority.rsplit_once(':').filter(|(_, port)| is_port(port)).map_or(authority, |(name, _)| name)
}

/// Whether `name` can only mean a device on this network.
pub(crate) fn is_local(name: &str) -> bool {
    let is_suffixed = name.len() > LOCAL_SUFFIX.len()
        && name.is_char_boundary(name.len() - LOCAL_SUFFIX.len())
        && name[name.len() - LOCAL_SUFFIX.len()..].eq_ignore_ascii_case(LOCAL_SUFFIX);
    name.parse::<IpAddr>().is_ok() || name.eq_ignore_ascii_case(LOOPBACK_NAME) || is_suffixed || !name.contains('.')
}

/// An authority as compared: lower case, default port gone.
fn plain(authority: &str) -> String {
    let lower = authority.to_ascii_lowercase();
    lower.strip_suffix(DEFAULT_PORT).map_or(lower.clone(), str::to_string)
}

/// Whether `origin` is the page served from `host`.
fn is_own(origin: &str, host: &str) -> bool {
    origin != NO_ORIGIN && origin.split_once("://").is_some_and(|(_, authority)| plain(authority) == plain(host))
}

/// Refuses what another site made a browser send.
pub(crate) fn admit(request: &Request, is_harmless: bool) -> Result<()> {
    let host = request.header("host").unwrap_or_default();
    if !host.is_empty() && !is_local(name(host)) {
        return Err(Fault::from(Failure::WrongHost));
    }
    if request.header("origin").is_some_and(|origin| !is_own(origin, host)) {
        return Err(Fault::from(Failure::CrossSite));
    }
    let is_foreign = request.header("sec-fetch-site").is_some_and(|site| OTHER_SITES.contains(&site));
    let is_opening = matches!(request.method, Method::Get | Method::Head)
        && request.header("sec-fetch-mode").is_none_or(|mode| mode == NAVIGATION);
    if is_foreign && !(is_harmless && is_opening) {
        return Err(Fault::from(Failure::CrossSite));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_without_port_and_judged_local() {
        assert_eq!(
            [name("kgb.local:8080"), name("192.168.1.20"), name("[::1]:80"), name("a:b")],
            ["kgb.local", "192.168.1.20", "::1", "a:b"]
        );
        for local in ["192.168.1.20", "::1", "localhost", "KgB.LOCAL", "console"] {
            assert!(is_local(local), "{local}");
        }
        for outside in ["some.example", "192.168.1.20.some.example", "local", ".local", "kgb.local.some.example"] {
            assert_eq!(is_local(outside), !outside.contains('.'), "{outside}");
        }
    }

    #[test]
    fn an_origin_is_own_only_at_the_same_authority() {
        assert!(is_own("http://192.168.1.20", "192.168.1.20") && is_own("http://Kgb.local:80", "kgb.local"));
        assert!(is_own("http://kgb.local:8080", "kgb.local:8080"));
        assert!(!is_own("https://some.example", "192.168.1.20") && !is_own("null", "192.168.1.20"));
        assert!(!is_own("http://192.168.1.20:8080", "192.168.1.20") && !is_own("192.168.1.20", "192.168.1.20"));
    }
}
