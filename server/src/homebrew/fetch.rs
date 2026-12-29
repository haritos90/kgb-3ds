//! Where the table is published, and what a transport reports.

use std::{fmt, io};

use crate::failure::{Failure, Fault};
use crate::net::dns;
use crate::net::waits::Waited;
pub use crate::platform::Trust;
use crate::x509::Refusal;

/// The repository on GitHub, as account/name.
macro_rules! repository {
    () => {
        "haritos90/kgb-3ds"
    };
}
pub(crate) use repository;

/// The repository that publishes the homebrew table.
pub const DATA_BASE: &str = "https://raw.githubusercontent.com/haritos90/universal-homebrew-info/main";
/// The table: column names, then a line per app.
pub const TABLE_NAME: &str = "homebrew.tsv";
/// The table's SHA-256, in hex.
pub const HASH_NAME: &str = "homebrew.sha256";
/// The repository that publishes the games table.
pub const GAMES_BASE: &str = "https://raw.githubusercontent.com/haritos90/3ds-games-info/main";

/// The services the app asks, by their domain.
const SERVICES: &[(&str, &str)] =
    &[("github.com", "GitHub"), ("githubusercontent.com", "GitHub"), ("db.universal-team.net", "Universal-DB")];

/// The service that answers from `host`, else the host itself.
fn who_answers(host: &str) -> &str {
    let host_is_in = |domain: &str| {
        let (host, domain) = (host.as_bytes(), domain.as_bytes());
        let (before, same) = host.split_at(host.len().saturating_sub(domain.len()));
        same.eq_ignore_ascii_case(domain) && (before.is_empty() || before.ends_with(b"."))
    };
    SERVICES.iter().find(|(domain, _)| host_is_in(domain)).map_or(host, |(_, name)| name)
}

/// Why a download failed, whatever carried it.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "horizon"), derive(Debug))]
pub enum FetchError {
    /// The console has no network.
    NoNetwork,
    /// The TLS handshake failed.
    Refused,
    /// The site stayed silent too long.
    TimedOut,
    /// The site, if named, answered with another status.
    Status(u32, Option<String>),
    /// The site moved the list more than once.
    Redirects,
    /// A redirect named no place to go.
    NoLocation,
    /// A redirect led away from https, to this address.
    Insecure(String),
    /// The site's name found no address.
    Unresolved(dns::Failure),
    /// The connection failed or broke.
    Lost(Fault),
    /// TLS failed; the client's own name for it.
    Tls(String),
    /// The certificate did not check, and the fetch needs it.
    Certificate(Refusal),
    /// A link's name led to this console itself.
    Console,
}

/// A refused certificate as a person reads it; display only.
pub fn certificate_fault(refusal: Refusal) -> Fault {
    let detail = match refusal {
        Refusal::UnknownAuthority(untrusted) => Some(untrusted.as_str().to_string()),
        Refusal::Unsupported(unsupported) => Some(unsupported.as_str().to_string()),
        _ => None,
    };
    Fault { failure: certificate_failure(refusal), detail }
}

/// The row that names a refused certificate.
fn certificate_failure(refusal: Refusal) -> Failure {
    match refusal {
        Refusal::OldSecurity => Failure::OldSecurity,
        Refusal::NotEncrypted => Failure::NotEncrypted,
        Refusal::UnknownAuthority(_) => Failure::UnknownAuthority,
        Refusal::WrongName => Failure::CertificateWrongName,
        Refusal::Expired => Failure::CertificateExpired,
        Refusal::Unsupported(_) => Failure::CertificateUnsupported,
        Refusal::BadSignature => Failure::CertificateSignatureWrong,
        Refusal::NoCertificate => Failure::NoCertificate,
        Refusal::CertificateChanged => Failure::CertificateChanged,
        Refusal::RedirectLeftHttps => Failure::InsecureRedirect,
    }
}

impl FetchError {
    /// The failure a person reads.
    pub fn fault(&self) -> Fault {
        let detailed = |failure, detail: &str| Fault { failure, detail: Some(detail.into()) };
        match self {
            FetchError::NoNetwork => Failure::NoWifi.into(),
            FetchError::Refused => Failure::SecureFailed.into(),
            FetchError::TimedOut => Failure::RequestTimeout.into(),
            FetchError::Status(status, host) => Fault::answered(host.as_deref().map(who_answers), *status),
            FetchError::Redirects => Failure::TooManyRedirects.into(),
            FetchError::NoLocation => Failure::InvalidReply.into(),
            FetchError::Insecure(target) => detailed(Failure::InsecureRedirect, target),
            FetchError::Unresolved(failure) => failure.fault(),
            FetchError::Lost(fault) => fault.clone(),
            FetchError::Tls(name) => detailed(Failure::SecureFailed, name),
            FetchError::Certificate(refusal) => certificate_fault(*refusal),
            FetchError::Console => Failure::LinkToConsole.into(),
        }
    }

    /// A stream's error; a transport's own keeps its kind.
    pub fn of_io(error: &io::Error) -> FetchError {
        match error.get_ref().and_then(|inner| inner.downcast_ref::<FetchError>()) {
            Some(fetch) => fetch.clone(),
            None => FetchError::Lost(Fault::of_io(error)),
        }
    }

    /// What a link's wait that gave up means.
    pub fn gave_up(waited: Waited) -> Option<FetchError> {
        match waited {
            Waited::Ready => None,
            Waited::TimedOut => Some(FetchError::TimedOut),
            Waited::Cancelled => Some(FetchError::Lost(Fault::cancelled())),
        }
    }
}

/// Its row's key; a person reads `fault` instead.
impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.fault().failure.key())
    }
}

#[cfg(target_os = "horizon")]
impl fmt::Debug for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for FetchError {}

/// Where a redirect from `from` to `location` leads.
pub fn follow(from: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_string();
    }
    let (scheme, rest) = from.split_once("://").unwrap_or(("https", from));
    if let Some(elsewhere) = location.strip_prefix("//") {
        return format!("{scheme}://{elsewhere}");
    }
    let host = rest.split('/').next().unwrap_or(rest);
    if location.starts_with('/') {
        return format!("{scheme}://{host}{location}");
    }
    let path = rest.get(host.len()..).unwrap_or_default();
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    format!("{scheme}://{host}{folder}/{location}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_fetch_error_has_its_row() {
        let rows = [
            (FetchError::NoNetwork, Failure::NoWifi),
            (FetchError::Refused, Failure::SecureFailed),
            (FetchError::TimedOut, Failure::RequestTimeout),
            (FetchError::Status(503, None), Failure::SiteAnswered),
            (FetchError::Status(404, None), Failure::SiteMissing),
            (FetchError::Status(410, None), Failure::SiteMissing),
            (FetchError::Redirects, Failure::TooManyRedirects),
            (FetchError::NoLocation, Failure::InvalidReply),
            (FetchError::Insecure("http://x".into()), Failure::InsecureRedirect),
            (FetchError::Unresolved(dns::Failure::NotFound), Failure::HostNotFound),
            (FetchError::Lost(Failure::ConnectFailed.into()), Failure::ConnectFailed),
            (FetchError::Tls("DecodeError".into()), Failure::SecureFailed),
            (FetchError::Console, Failure::LinkToConsole),
        ];
        for (error, row) in rows {
            assert_eq!(error.fault().failure, row, "{error:?}");
        }
        assert_eq!(FetchError::Status(503, None).fault().detail.as_deref(), Some("503"));
        assert_eq!(FetchError::Redirects.to_string(), "too_many_redirects");
    }

    #[test]
    fn redirects_resolve_against_the_old_address() {
        let from = "https://db.universal-team.net/unistore/universal-db.unistore";
        let cases = [
            ("http://mirror.example/list", "http://mirror.example/list"),
            ("//cdn.example/list", "https://cdn.example/list"),
            ("/v2/list.unistore", "https://db.universal-team.net/v2/list.unistore"),
            ("other.unistore", "https://db.universal-team.net/unistore/other.unistore"),
        ];
        for (location, wanted) in cases {
            assert_eq!(follow(from, location), wanted, "{location}");
        }
        assert_eq!(follow("https://host.example", "list"), "https://host.example/list");
        assert_eq!(follow("https://host.example", "/list"), "https://host.example/list");
    }

    #[test]
    fn each_certificate_refusal_has_its_row() {
        use crate::x509::{Algorithm, Unsupported, Untrusted};
        let rows = [
            (Refusal::OldSecurity, Failure::OldSecurity, None),
            (Refusal::NotEncrypted, Failure::NotEncrypted, None),
            (Refusal::UnknownAuthority(Untrusted::NoRoot), Failure::UnknownAuthority, Some("NoRoot")),
            (Refusal::WrongName, Failure::CertificateWrongName, None),
            (Refusal::Expired, Failure::CertificateExpired, None),
            (
                Refusal::Unsupported(Unsupported::Algorithm(Algorithm::Other)),
                Failure::CertificateUnsupported,
                Some("Algorithm(Other)"),
            ),
            (Refusal::BadSignature, Failure::CertificateSignatureWrong, None),
            (Refusal::NoCertificate, Failure::NoCertificate, None),
            (Refusal::CertificateChanged, Failure::CertificateChanged, None),
            (Refusal::RedirectLeftHttps, Failure::InsecureRedirect, None),
        ];
        for (refusal, row, detail) in rows {
            let fault = FetchError::Certificate(refusal).fault();
            assert_eq!((fault.failure, fault.detail.as_deref()), (row, detail), "{refusal:?}");
        }
        let line = FetchError::Certificate(Refusal::NoCertificate).fault().line(lang::Language::DEFAULT);
        assert_eq!(line, "No certificate from the site, report it if it lasts");
    }

    #[test]
    fn a_refused_handshake_says_so() {
        let line = |error: FetchError| error.fault().line(lang::Language::DEFAULT);
        assert_eq!(line(FetchError::Refused), "Secure connection failed, try again later");
    }

    #[test]
    fn an_error_status_names_who_answered_and_gives_its_status() {
        let line = |status: u32, host: Option<&str>| {
            FetchError::Status(status, host.map(Into::into)).fault().line(lang::Language::DEFAULT)
        };
        let github = [
            "github.com",
            "api.github.com",
            "raw.githubusercontent.com",
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
            "GitHub.COM",
        ];
        for host in github {
            assert_eq!(line(404, Some(host)), "GitHub answered an error (404), report it if it lasts", "{host}");
        }
        assert_eq!(line(503, Some("github.com")), "GitHub answered an error (503), try again later");
        let universal = line(404, Some("db.universal-team.net"));
        assert_eq!(universal, "Universal-DB answered an error (404), report it if it lasts");
        assert_eq!(line(503, Some("example.org")), "example.org answered an error (503), try again later");
        // A name only ending like a domain is not it.
        let lookalike = line(404, Some("notgithub.com"));
        assert_eq!(lookalike, "notgithub.com answered an error (404), report it if it lasts");
        assert_eq!(line(404, None), "Site answered an error (404), report it if it lasts");
        assert_eq!(line(503, None), "Site answered an error (503), try again later");
    }

    #[test]
    fn a_page_that_is_gone_is_not_retried_but_another_error_is() {
        let fix = |status: u32| Fault::answered(Some("GitHub"), status).failure.fix(lang::Language::DEFAULT);
        for gone in [404, 410] {
            assert_eq!(fix(gone), "report it if it lasts", "{gone}");
        }
        for other in [400, 403, 429, 500, 502, 503] {
            assert_eq!(fix(other), "try again later", "{other}");
        }
    }

    #[test]
    fn the_status_shows_once_in_the_log_and_the_api() {
        let language = lang::Language::DEFAULT;
        let fault = FetchError::Status(404, Some("raw.githubusercontent.com".into())).fault();
        assert_eq!(fault.record(language), "GitHub answered an error (404)");
        let json = fault.json(crate::json::Object::new(), language).end();
        assert_eq!(
            json,
            r#"{"code":"site_missing","error":"GitHub answered an error (404)","fix":"Report it if it lasts"}"#
        );
        let busy = Fault::answered(Some("GitHub"), 503).json(crate::json::Object::new(), language).end();
        assert_eq!(
            busy,
            r#"{"code":"site_answered","error":"GitHub answered an error (503)","fix":"Try again later"}"#
        );
        // An older row has only the status.
        let old = Fault { failure: Failure::SiteAnswered, detail: Some("503".into()) };
        assert_eq!(old.record(language), "site answered an error (503)");
    }
}
