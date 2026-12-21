//! Host names against alternative names, one rule at a time.

use super::build::tlv;
use super::*;

/// The contents of a GeneralNames holding these DNS names.
fn dns_names(names: &[&str]) -> Vec<u8> {
    names.iter().flat_map(|name| tlv(0x82, name.as_bytes())).collect()
}

fn is_covered(names: &[&str], host: &str) -> bool {
    host::check(Some(&dns_names(names)), host).is_ok()
}

#[test]
fn names_match_whole_and_in_any_case() {
    assert!(is_covered(&["files.example.com"], "files.example.com"));
    assert!(is_covered(&["FILES.Example.com"], "files.EXAMPLE.com"));
    assert!(is_covered(&["other.example.com", "files.example.com"], "files.example.com"));
    for host in ["example.com", "iles.example.com", "files.example.co", "files.example.com.example.org"] {
        assert!(!is_covered(&["files.example.com"], host), "{host}");
    }
}

#[test]
fn a_wildcard_stands_for_one_whole_leftmost_label() {
    let wildcard = ["*.example.com"];
    assert!(is_covered(&wildcard, "files.example.com"));
    assert!(is_covered(&wildcard, "xn--bcher-kva.example.com"));
    for host in ["example.com", "a.files.example.com", "files.example.org", "filesexample.com"] {
        assert!(!is_covered(&wildcard, host), "{host}");
    }
}

#[test]
fn other_wildcards_cover_nothing() {
    for pattern in ["*.com", "*", "*.", "f*.example.com", "*s.example.com", "files.*.com", "*.*.example.com"] {
        for host in ["files.example.com", "example.com", "a.b.example.com", "s.example.com"] {
            assert!(!is_covered(&[pattern], host), "{pattern} {host}");
        }
    }
}

#[test]
fn only_dns_names_count() {
    let address = [0x87, 4, 192, 168, 1, 20];
    let mixed = [&address[..], &tlv(0x86, b"https://files.example.com/"), &dns_names(&["files.example.com"])].concat();
    assert_eq!(host::check(Some(&mixed), "files.example.com"), Ok(()));
    assert_eq!(host::check(Some(&address), "192.168.1.20"), Err(Refusal::WrongName));
    assert_eq!(host::check(None, "files.example.com"), Err(Refusal::WrongName));
}

#[test]
fn hosts_that_are_no_dns_names_are_refused() {
    let long_label = "a".repeat(64);
    let long_host = format!("{}.example.com", ["abcdefghi"; 25].join("."));
    let hosts =
        ["192.168.1.20", "files..example.com", "files.example.com.", ".example.com", "exa_mple.com", "bücher.example"];
    for host in hosts.iter().copied().chain([format!("{long_label}.example.com").as_str(), long_host.as_str(), ""]) {
        assert!(!is_covered(&[host, "*.example.com"], host), "{host}");
    }
    let longest_label = format!("{}.example.com", "a".repeat(63));
    assert!(is_covered(&[&longest_label], &longest_label));
}

#[test]
fn a_nul_or_a_trailing_dot_matches_nothing() {
    for pattern in ["files.example.com\0", "files.example.com\0.example.org", "files.example.com.", "*.example.com."] {
        assert!(!is_covered(&[pattern], "files.example.com"), "{pattern:?}");
    }
    for host in ["files.example.com\0", "files.example.com\0.example.org", "files.example.com.", "files\0.example.com"]
    {
        assert!(!is_covered(&[host, "files.example.com", "*.example.com"], host), "{host:?}");
    }
}
