//! A link's parts, as the console asks for it.

use std::borrow::Cow;
use std::net::Ipv4Addr;

use sha2::{Digest, Sha256};

use crate::failure::Failure;
use crate::paths;
use crate::platform::Rest;

/// The ports a link means unless it names one.
const HTTP_PORT: u16 = 80;
const HTTPS_PORT: u16 = 443;
const LOOPBACK_NAME: &str = "localhost";
const LOOPBACK_SUFFIX: &str = ".localhost";

/// What names this console besides loopback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Own {
    pub ip: Option<Ipv4Addr>,
    /// Its Bonjour name, while the server answers to one.
    pub name: Option<String>,
}

/// Whether `ip` is loopback, in 0.0.0.0/8, broadcast or `own`.
pub fn is_console_ip(ip: Ipv4Addr, own: Option<Ipv4Addr>) -> bool {
    ip.is_loopback() || ip.octets()[0] == 0 || ip.is_broadcast() || Some(ip) == own
}

/// Where an `http` or `https` link points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub is_secure: bool,
    /// Lower case: a name or an IPv4 address.
    pub host: String,
    pub port: u16,
    /// From the first `/`, query included, fragment dropped.
    pub path: String,
}

/// Bytes of a hop's digest.
pub const HOP_BYTES: usize = 32;
/// Final hop digest: address without its query.
pub type Hop = [u8; HOP_BYTES];

/// The scheme `link` starts with, if it names one.
pub(super) fn scheme_of(link: &str) -> Option<&str> {
    let (scheme, _) = link.split_once("://")?;
    let mut letters = scheme.bytes();
    let is_scheme = letters.next().is_some_and(|first| first.is_ascii_alphabetic())
        && letters.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'));
    is_scheme.then_some(scheme)
}

/// A link without credentials, query or fragment, for display.
#[optimize(size)]
pub fn logged(link: &str) -> Cow<'_, str> {
    let link = link.split(['?', '#']).next().unwrap_or(link);
    // A later `://` is part of the path.
    let scheme_end = link.find("://").filter(|at| link.find('/') == Some(at + 1));
    let authority_at = scheme_end.map_or(0, |at| at + "://".len());
    let rest = &link[authority_at..];
    let authority = &rest[..rest.find('/').unwrap_or(rest.len())];
    let Some(at) = authority.rfind('@') else { return Cow::Borrowed(link) };
    let host_at = authority_at + at + 1;
    Cow::Owned(format!("{}{}", &link[..authority_at], &link[host_at..]))
}

/// Bytes past ASCII percent-encoded, so the request line stays ASCII.
fn encoded(path: &str) -> String {
    path.bytes()
        .map(|byte| if byte.is_ascii() { char::from(byte).to_string() } else { format!("%{byte:02X}") })
        .collect()
}

impl Address {
    /// This address's hop digest: scheme, host, port and path.
    pub fn hop_digest(&self) -> Hop {
        let path = self.path.split('?').next().unwrap_or_default();
        let scheme = if self.is_secure { "https" } else { "http" };
        Sha256::digest(format!("{scheme}://{}:{}{path}", self.host, self.port)).into()
    }

    /// Reads `http[s]://host[:port][/path]`; other schemes are refused.
    #[optimize(size)]
    pub fn parse(link: &str) -> Result<Address, Failure> {
        let scheme = scheme_of(link).ok_or(Failure::LinkInvalid)?;
        let is_secure = match scheme.to_ascii_lowercase().as_str() {
            "http" => false,
            "https" => true,
            _ => return Err(Failure::LinkUnsupported),
        };
        if link.bytes().any(|byte| byte.is_ascii_control() || byte == b' ') {
            return Err(Failure::LinkInvalid);
        }
        let rest = &link[scheme.len() + "://".len()..];
        let rest = rest.split('#').next().unwrap_or(rest);
        let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        if authority.contains('@') {
            return Err(Failure::LinkCredentials);
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok().filter(|port| *port != 0).ok_or(Failure::LinkInvalid)?),
            None => (authority, if is_secure { HTTPS_PORT } else { HTTP_PORT }),
        };
        // One trailing dot names the same host.
        let host = host.strip_suffix('.').unwrap_or(host);
        // IPv6 brackets and other letters fail here.
        let is_name = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_');
        if host.is_empty() || !host.bytes().all(is_name) {
            return Err(Failure::LinkInvalid);
        }
        // A number last means an address, written as four numbers.
        let last = host.rsplit('.').next().unwrap_or_default();
        let is_number = last.bytes().all(|byte| byte.is_ascii_digit()) || last.to_ascii_lowercase().starts_with("0x");
        if is_number && host.parse::<Ipv4Addr>().is_err() {
            return Err(Failure::LinkInvalid);
        }
        let path = if path.starts_with('/') { encoded(path) } else { format!("/{}", encoded(path)) };
        Ok(Address { is_secure, host: host.to_ascii_lowercase(), port, path })
    }

    /// Whether it names this console, or no host at all.
    pub fn is_console(&self, own: &Own) -> bool {
        let is_loopback_name = self.host == LOOPBACK_NAME || self.host.ends_with(LOOPBACK_SUFFIX);
        let is_own_name = own.name.as_deref().is_some_and(|name| self.host.eq_ignore_ascii_case(name));
        is_loopback_name || is_own_name || self.host.parse().is_ok_and(|ip| is_console_ip(ip, own.ip))
    }

    fn scheme(&self) -> &'static str {
        if self.is_secure { "https" } else { "http" }
    }

    /// `host`, or `host:port` past the scheme's own port.
    pub fn authority(&self) -> String {
        match (self.is_secure, self.port) {
            (false, HTTP_PORT) | (true, HTTPS_PORT) => self.host.clone(),
            (_, port) => format!("{}:{port}", self.host),
        }
    }

    /// Where a redirect to `location` leads.
    pub fn follow(&self, location: &str) -> String {
        if scheme_of(location).is_some() {
            return location.to_string();
        }
        let (scheme, authority) = (self.scheme(), self.authority());
        let file = self.path.split('?').next().unwrap_or_default();
        if let Some(elsewhere) = location.strip_prefix("//") {
            format!("{scheme}://{elsewhere}")
        } else if location.starts_with('/') {
            format!("{scheme}://{authority}{location}")
        } else if location.starts_with('?') {
            format!("{scheme}://{authority}{file}{location}")
        } else {
            let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
            format!("{scheme}://{authority}{folder}/{location}")
        }
    }

    /// The GET request; the site closes the stream after answering.
    pub fn request(&self, agent: &str, rest: Option<&Rest>) -> String {
        let (path, host) = (&self.path, self.authority());
        // Offsets count the file's own bytes, never a coding's.
        let mut request =
            format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {agent}\r\nAccept-Encoding: identity\r\n");
        let is_plain = |rest: &&Rest| !rest.validator.bytes().any(|byte| byte.is_ascii_control());
        if let Some(rest) = rest.filter(is_plain) {
            request = format!("{request}Range: bytes={}-\r\nIf-Range: {}\r\n", rest.from, rest.validator);
        }
        request + "Connection: close\r\n\r\n"
    }

    /// The path's last part, decoded, as a card name.
    pub fn file_name(&self) -> Option<String> {
        let file = self.path.split('?').next().unwrap_or_default();
        let last = paths::decode(file.rsplit('/').next().unwrap_or_default(), false)?;
        let name = if paths::is_valid_name(&last) { last } else { paths::clean_name(&last) };
        paths::is_valid_name(&name).then_some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(link: &str) -> Address {
        Address::parse(link).unwrap_or_else(|failure| panic!("{link}: {failure:?}"))
    }

    #[test]
    fn links_read_as_their_parts() {
        let address = parsed("HTTPS://Files.Example.com:8443/a%20b/app.cia?x=1#top");
        assert_eq!(address.host, "files.example.com");
        assert_eq!((address.is_secure, address.port), (true, 8443));
        assert_eq!(address.path, "/a%20b/app.cia?x=1");
        assert_eq!(address.authority(), "files.example.com:8443");
        assert_eq!(parsed("http://192.168.1.20").path, "/");
        assert_eq!(parsed("http://192.168.1.20?x").path, "/?x");
        assert_eq!(parsed("http://192.168.1.20:80/a").authority(), "192.168.1.20");
        assert_eq!(parsed("http://example.com/café.cia").path, "/caf%C3%A9.cia");
        let request = parsed("http://example.com:8080/app.cia").request("agent/1", None);
        let wanted = "GET /app.cia HTTP/1.1\r\nHost: example.com:8080\r\nUser-Agent: agent/1\r\n";
        let plain = format!("{wanted}Accept-Encoding: identity\r\n");
        assert_eq!(request, format!("{plain}Connection: close\r\n\r\n"));
        let rest = Rest { from: 4_294_967_294, validator: "\"v1\"".into() };
        let ranged = parsed("http://example.com:8080/app.cia").request("agent/1", Some(&rest));
        let asked = "Range: bytes=4294967294-\r\nIf-Range: \"v1\"\r\n";
        assert_eq!(ranged, format!("{plain}{asked}Connection: close\r\n\r\n"));
        let injected = Rest { from: 1, validator: "\"v1\"\r\nX-Evil: 1".into() };
        let refused = parsed("http://example.com:8080/app.cia").request("agent/1", Some(&injected));
        assert_eq!(refused, request, "a validator with a line break asks nothing");
    }

    #[test]
    fn other_schemes_and_odd_links_are_refused() {
        for link in ["ftp://example.com/a.cia", "file:///etc/passwd", "javascript://x", "data://x"] {
            assert_eq!(Address::parse(link), Err(Failure::LinkUnsupported), "{link}");
        }
        let odd = [
            "example.com/a.cia",
            "http://",
            "http://[::1]/a.cia",
            "http://example.com:0/a",
            "http://example.com:99999/a",
            "http://example.com:/a",
            "http://exa mple.com/a",
            "http://example.com/a\r\nX-Evil: 1",
            "http://bücher.example/a",
            "1http://example.com",
        ];
        for link in odd {
            assert_eq!(Address::parse(link), Err(Failure::LinkInvalid), "{link:?}");
        }
    }

    #[test]
    fn credentials_are_refused_before_the_host_or_port_is_read() {
        let links = [
            "http://user:pass@host/file",
            "http://user@host/file",
            "https://user:p%40ss@host:8080/a?b#c",
            "http://@host/",
            "http://a@b@host/x",
        ];
        for link in links {
            assert_eq!(Address::parse(link), Err(Failure::LinkCredentials), "{link:?}");
        }
    }

    #[test]
    fn the_console_itself_is_known() {
        let own = &Own { ip: Some(Ipv4Addr::new(192, 168, 1, 30)), name: None };
        for link in ["http://127.0.0.1/a", "http://127.8.9.10/a", "http://LOCALHOST/a", "http://app.localhost/a"] {
            assert!(parsed(link).is_console(own), "{link}");
        }
        assert!(parsed("http://0.0.0.0:8080/a").is_console(own));
        assert!(parsed("http://192.168.1.30/a").is_console(own));
        for link in
            ["http://192.168.1.31/a", "http://192.168.1.2/a", "https://example.com/a", "http://localhost.example/a"]
        {
            assert!(!parsed(link).is_console(own), "{link}");
        }
    }

    #[test]
    fn redirects_resolve_against_the_link() {
        let from = parsed("https://example.com:8443/files/app.cia?id=4");
        let cases = [
            ("http://mirror.example/app.cia", "http://mirror.example/app.cia"),
            ("//cdn.example/app.cia", "https://cdn.example/app.cia"),
            ("/v2/app.cia", "https://example.com:8443/v2/app.cia"),
            ("other.cia", "https://example.com:8443/files/other.cia"),
            ("?id=5", "https://example.com:8443/files/app.cia?id=5"),
            ("/go?to=http://elsewhere.example/x", "https://example.com:8443/go?to=http://elsewhere.example/x"),
            ("ftp://example.com/x", "ftp://example.com/x"),
        ];
        for (location, wanted) in cases {
            assert_eq!(from.follow(location), wanted, "{location}");
        }
    }

    #[test]
    fn shown_links_omit_credentials_queries_and_fragments() {
        let cases = [
            ("http://user:pass@host/file", "http://host/file"),
            ("http://user@host/file", "http://host/file"),
            ("https://user:p%40ss@host:8080/a?b#c", "https://host:8080/a"),
            ("http://@host/", "http://host/"),
            ("http://a@b@host/x", "http://host/x"),
            ("http://host/a@b", "http://host/a@b"),
            ("http://host/a?mail=x@y", "http://host/a"),
            ("user:pass@host/file", "host/file"),
            ("user@host", "host"),
            ("ht!tp://user:pass@host/x", "ht!tp://host/x"),
            ("://user:pass@host/x", "://host/x"),
            ("host/a@b", "host/a@b"),
            ("host/a?mail=x@y", "host/a"),
            ("user:pass@host/a://b", "host/a://b"),
            ("HTTPS://User:Pass@Files.Example.com/A?b#c", "HTTPS://Files.Example.com/A"),
            ("example.com/a.cia", "example.com/a.cia"),
            ("example.com/a.cia?token=1#top", "example.com/a.cia"),
        ];
        for (link, wanted) in cases {
            assert_eq!(logged(link), wanted, "{link:?}");
        }
        assert!(matches!(logged("http://host/a@b"), Cow::Borrowed(_)));
        assert!(matches!(logged("host/a@b"), Cow::Borrowed(_)));
        assert!(matches!(logged("http://user@host/"), Cow::Owned(_)));
    }

    #[test]
    fn file_names_come_from_the_path_alone() {
        let name = |link: &str| parsed(link).file_name();
        assert_eq!(name("http://example.com/dl/My%20App.3dsx?raw=1").as_deref(), Some("My App.3dsx"));
        assert_eq!(name("http://example.com/dl/a%3Ab.3dsx").as_deref(), Some("a b.3dsx"));
        assert_eq!(name("http://example.com/dl/..").as_deref(), None);
        assert_eq!(name("http://example.com/dl/%2E%2E%2Fescape.3dsx").as_deref(), Some(".. escape.3dsx"));
        assert_eq!(name("http://example.com/").as_deref(), None);
    }

    #[test]
    fn hop_digest_tracks_scheme_host_port_and_path_without_query_or_case() {
        let base = parsed("https://Files.Example.com:8443/dl/app.cia?sig=1#top").hop_digest();
        for same in
            ["HTTPS://files.example.com:8443/dl/app.cia?sig=2#end", "https://FILES.EXAMPLE.COM.:8443/dl/app.cia"]
        {
            assert_eq!(parsed(same).hop_digest(), base, "{same}");
        }
        for other in [
            "http://files.example.com:8443/dl/app.cia",
            "https://other.example.com:8443/dl/app.cia",
            "https://files.example.com:443/dl/app.cia",
            "https://files.example.com:8443/dl/other.cia",
        ] {
            assert_ne!(parsed(other).hop_digest(), base, "{other}");
        }
    }
}
