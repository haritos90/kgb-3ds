use super::*;
use crate::install::link::{Own, check};

/// Asserts what each link of `cases` is shown as.
fn shows(cases: &[(&str, &str)]) {
    for (link, wanted) in cases {
        assert_eq!(logged(link), *wanted, "{link:?}");
    }
}

#[test]
fn shown_links_omit_credentials_queries_and_fragments() {
    shows(&[
        ("http://user:pass@host/file", "http://host/file"),
        ("http://user@host/file", "http://host/file"),
        ("https://user:p%40ss@host:8080/a?b#c", "https://host:8080/a"),
        ("http://@host/", "http://host/"),
        ("http://a@b@host/x", "http://host/x"),
        ("user:pass@host/file", "host/file"),
        ("user@host", "host"),
        ("user:pass@host/a://b", "host/a://b"),
        ("HTTPS://User:Pass@Files.Example.com/A?b#c", "HTTPS://Files.Example.com/A"),
        ("ftp://user:pass@host/x", "ftp://host/x"),
        ("example.com/a.cia", "example.com/a.cia"),
        ("example.com:8080/a.cia?token=1#top", "example.com:8080/a.cia"),
    ]);
    assert!(matches!(logged("http://user@host/"), Cow::Owned(_)));
}

#[test]
fn an_at_sign_in_a_path_stays_readable() {
    let links = [
        "https://example.org/pkg@1.2.3/file",
        "example.org/pkg@1.2.3/file",
        "https://example.org/@name/a%40b.cia",
        "https://example.org./a@b:c.cia",
        "http://192.168.1.20/a@b.cia",
        "http://192.168.1.20:8080/pkg@1.2.3/a.cia",
        "ftp://example.org/a@b.cia",
    ];
    for link in links {
        assert_eq!(logged(link), link);
        assert!(matches!(logged(link), Cow::Borrowed(_)), "{link}");
    }
    shows(&[
        ("http://example.org/a?mail=x@y", "http://example.org/a"),
        ("http://example.org/a#x@y", "http://example.org/a"),
        ("http://192.168.1.20:8080/a.cia?mail=x@y", "http://192.168.1.20:8080/a.cia"),
    ]);
}

#[test]
fn a_password_with_a_slash_is_hidden() {
    shows(&[
        ("https://user:pa/ss@host/f", "https://***@host/f"),
        ("https://user:pa/ss@files.example.com:8443/a.cia?b#c", "https://***@files.example.com:8443/a.cia"),
        ("https://user:p@ss/word@host/f", "https://***@host/f"),
        ("https://us.er:p@s.s/word@host/f", "https://***@host/f"),
        ("https://user:80/ss@host/f", "https://***@host/f"),
        ("https://us.er:80/ss@host/f", "https://***@host/f"),
        ("https://:pa/ss@host/f", "https://***@host/f"),
        ("https://to/ken@host/f", "https://***@host/f"),
        ("https://user:pa /ss@host/f", "https://***@host/f"),
    ]);
}

#[test]
fn a_mistyped_scheme_hides_the_password_after_it() {
    shows(&[
        ("http://https:/user:pass@host/f", "http://***@host/f"),
        ("https:/user:pass@host/f", "***@host/f"),
        ("http://https//user:pass@host/f", "http://***@host/f"),
        ("http://https.//user:pass@host/f", "http://***@host/f"),
        ("http://htps//token@host/f", "http://***@host/f"),
        ("https://https://user:pass@host/f", "https://***@host/f"),
        ("htps://user:pa/ss@host/f", "htps://***@host/f"),
        ("HTTPS://User:Pa/ss@Host/F", "HTTPS://***@Host/F"),
        ("ht!tp://user:pass@host/x", "***@host/x"),
        ("://user:pass@host/x", "***@host/x"),
        ("http:////user:pass@host/x", "http://***@host/x"),
        ("http://https:\\\\user:pass@host\\f", "http://***"),
        ("http://example.org/https://user:pass@host/f", "http://***@host/f"),
        ("http://example.org/https%3A//user%3Apass@host/f", "http://***@host/f"),
    ]);
}

#[test]
fn an_encoded_at_sign_ends_a_password_too() {
    shows(&[
        ("https://user:pass%40host/f", "https://host/f"),
        ("https://user:pa@ss%40host/f", "https://host/f"),
        ("http://https//user:pass%40host/f", "http://***@host/f"),
        ("http://https%3A%2F%2Fuser%3Apass%40host%2Ff", "http://***"),
        ("https://user:pass@host/a%40b", "https://***@b"),
    ]);
}

#[test]
fn nothing_is_shown_after_an_at_sign_that_ends_no_password_for_sure() {
    shows(&[
        ("https://user:pa?ss@host/f", "https://***"),
        ("https://user:pa#ss@host/f", "https://***"),
        ("https://user:pass@host/a?mail=x@y", "https://***"),
        ("http://example.org:8080/a?token=x@y", "http://***"),
        ("http://user:pass@[::1]/f", "http://***"),
        ("https://user:p@ss:word", "https://***"),
        ("https://user:pass@", "https://***"),
    ]);
}

#[test]
fn a_refused_link_without_an_at_sign_ends_where_a_password_may_begin() {
    shows(&[
        ("https://user:pass", "https://user:***"),
        ("https://user:pass/f", "https://user:***"),
        ("https://user:pa?ss", "https://user:***"),
        ("https://user:pass%2540host/f", "https://user:***"),
        ("http://https%253A%252F%252Fuser%253Apass%2540host", "http://https%***"),
        ("http://https:/user:pass", "http://https:/user:***"),
        ("http://https//user:pass", "http://https//user:***"),
        ("http://example.com:99999/a", "http://example.com:***"),
        ("http://https:/example.com/a.cia", "http://https:/example.com/a.cia"),
        ("http://https//example.com/a.cia?token=1", "http://https//example.com/a.cia"),
        ("http://https", "http://https"),
        ("https://", "https://"),
        ("", ""),
    ]);
}

#[test]
fn full_width_marks_hide_a_password_too() {
    shows(&[
        ("https://user\u{ff1a}pass\u{ff20}host/f", "https://host/f"),
        ("https://user\u{ff1a}pa/ss\u{ff20}host/f", "https://***@host/f"),
        ("https://user\u{fe55}pa/ss\u{fe6b}host/f", "https://***@host/f"),
        ("http://https//user\u{ff1a}pass\u{ff20}host/f", "http://***@host/f"),
        ("https://https//user%EF%BC%9Apa/ss%ef%bc%a0host/f", "https://***@host/f"),
        ("http://example.org/https\u{ff1a}//user\u{ff1a}pass@host/f", "http://***@host/f"),
        ("https://user\u{ff1a}pass/f", "https://user\u{ff1a}***"),
        ("http://https//user\u{ff1a}pass/f", "http://https//user\u{ff1a}***"),
    ]);
    for link in ["https://example.org/a\u{ff20}b.cia", "https://example.org/a\u{ff1a}b.cia"] {
        assert_eq!(logged(link), link);
    }
}

#[test]
fn an_unreadable_host_ends_at_the_first_letter_no_host_holds() {
    shows(&[
        ("https://user;pass/f", "https://user;***"),
        ("https://user pass", "https://user ***"),
        ("https://user!pass/f:x", "https://user!***"),
        ("https:///user:pass", "https:///user:***"),
        ("https://:pass", "https://:***"),
        ("http://https::pass", "http://https::***"),
        ("http://[::1]/a.cia", "http://[***"),
        ("http:///example.com/a.cia", "http:///example.com/a.cia"),
        ("http://https:/example.com:8080/a.cia", "http://https:/example.com:8080/a.cia"),
    ]);
}

#[test]
fn a_host_that_may_start_a_token_is_not_named() {
    let cases = [
        ("https://to/ken@files.example.com/a.cia", Some("***")),
        ("https://to/ken%40files.example.com/a.cia", Some("***")),
        ("https://to/ken\u{ff20}files.example.com/a.cia", Some("***")),
        ("https://to/ken?x@files.example.com/a.cia", Some("***")),
        ("http://https//token@files.example.com/a.cia", Some("https")),
        ("https://user:80/pass@files.example.com/a.cia", Some("user")),
        ("https://example.org/pkg@1.2.3/a.cia", Some("example.org")),
        ("http://192.168.1.20:8080/a@b.cia", Some("192.168.1.20")),
        ("http://nas/a.cia", Some("nas")),
        ("https://to:ken@files.example.com/a.cia", None),
    ];
    for (link, wanted) in cases {
        assert_eq!(shown_host(link).as_deref(), wanted, "{link}");
    }
}

#[test]
fn a_link_with_a_hidden_host_is_known_by_its_end() {
    let cases = [
        ("http://nas/a@b.cia", "***@b.cia", "***@b.cia"),
        ("http://nas/a%40b.cia", "***@b.cia", "***@b.cia"),
        ("http://nas/b@c/a.cia", "***@c", "***@c"),
        ("https://to/ken@files.example.com/a.cia", "***@files.example.com", "***@files.example.com"),
        ("http://nas/a.cia?mail=x@y", "***", "nas"),
        ("http://nas/a.cia#x@y", "***", "nas"),
        ("http://nas:8080/a@b.cia", "nas", "nas"),
        ("http://nas/a.cia", "nas", "nas"),
        ("https://example.org/pkg@1.2.3/a.cia", "example.org", "example.org"),
    ];
    for (link, site, asked) in cases {
        assert_eq!((shown_site(link).as_deref(), asked_site(link).as_deref()), (Some(site), Some(asked)), "{link}");
    }
    assert_eq!((shown_site("https://to:ken@host/f"), asked_site("https://to:ken@host/f")), (None, None));
}

#[test]
fn a_query_is_cut_where_its_question_mark_is_mistyped() {
    let file = "https://files.example.com/a.cia";
    let queries = [
        "%3Ftoken=secret",
        "%3fsecret",
        "&token=secret",
        "&x&token=secret/word",
        "%26token%3Dsecret",
        "%23token=secret",
        "%3Ftoken=se@cret",
        "\u{ff1f}secret",
        "\u{ff1f}token=se@cret",
        "\u{fe56}secret",
        "\u{ff03}secret",
        "\u{fe5f}secret",
        "\u{ff06}token=secret",
        "&token\u{ff1d}secret",
        "\u{fe60}token\u{fe66}secret",
        "%EF%BC%9Ftoken=secret",
        "%EF%B9%96token%EF%B9%A6secret",
        "%EF%BC%83token=secret",
        "%EF%B9%9Ftoken=secret",
        "%EF%BC%86token%EF%BC%9Dsecret",
        "%EF%B9%A0token=secret",
    ];
    for query in queries {
        let link = format!("{file}{query}");
        assert_eq!((logged(&link).as_ref(), shown_file(&link).as_deref()), (file, Some("a.cia")), "{link}");
        assert_eq!(last_part(&link), "a.cia", "{link}");
        assert_eq!(bare(&link), link, "a record keeps what it kept");
    }
    shows(&[
        ("https://user:pa/ss@host/a.cia&token=secret", "https://***@host/a.cia"),
        ("https://user:pa%3Fss@host/f", "https://***"),
    ]);
    assert_eq!(shown_file("https://files.example.com/%3Ftoken=secret"), None);
}

#[test]
fn a_name_that_holds_a_mark_of_a_query_stays_whole() {
    let names = [
        ("Sun%20&%20Moon.cia", "Sun & Moon.cia"),
        ("Disc%20%232.cia", "Disc #2.cia"),
        ("a&b/v=2/c.cia", "c.cia"),
        ("Sun\u{ff06}Moon.cia", "Sun\u{ff06}Moon.cia"),
        ("Who%EF%BC%9F.cia", "Who\u{ff1f}.cia"),
        ("Disc%20%EF%BC%832.cia", "Disc \u{ff03}2.cia"),
    ];
    for (path, name) in names {
        let link = format!("https://files.example.com/{path}");
        assert_eq!((logged(&link).as_ref(), shown_file(&link).as_deref()), (link.as_str(), Some(name)));
    }
}

#[test]
fn a_full_width_slash_shows_no_password() {
    shows(&[
        ("https://user:pa\u{ff0f}ss@host/f", "https://host/f"),
        ("https://us.er\u{ff0f}pass@host/f", "https://host/f"),
        ("https://user:pass@host\u{ff0f}f", "https://***"),
        ("https:\u{ff0f}\u{ff0f}user:pass/f", "https:\u{ff0f}***"),
        ("https://user\u{ff0f}pass", "https://user\u{ff0f}***"),
        ("https://files.example.com\u{ff0f}a.cia\u{ff1f}token=secret", "https://files.example.com\u{ff0f}***"),
        ("http://https\u{ff1a}\u{ff0f}\u{ff0f}user\u{ff1a}pass\u{ff20}host\u{ff0f}f", "http://***"),
    ]);
}

#[test]
fn a_password_that_starts_as_a_port_stays_hidden() {
    shows(&[
        ("http://https//user:1234/word", "http://https//user:***"),
        ("http://https:/user:1234/word", "http://https:/user:***"),
        ("https:///user:1234", "https:///user:***"),
        ("https:///user/12:word", "https:///user/***"),
        ("https:///us.er/12:word", "https:///us.er/***"),
        ("http://https//user/12%2Fword", "http://https//user/***"),
        ("https://user:12&x=word", "https://user:***"),
        ("https://user:12%3Fword", "https://user:***"),
        ("https://user:12%26x=word/f", "https://user:***"),
        ("http://https:/example.com:8080/a%20b.cia", "http://https:/example.com:8080/a%20b.cia"),
        ("http://https:/nas/a.cia", "http://https:/nas/a.cia"),
        ("http://nas:8080/a.cia&token=word", "http://nas:8080/a.cia"),
    ]);
    assert_eq!(shown_file("http://https//user:1234"), None);
}

#[test]
fn no_typed_link_shows_a_part_of_its_password() {
    let starts = [
        "https://",
        "HTTP://",
        "https:/",
        "https//",
        "https:",
        "https",
        "htps://",
        "htps//",
        "https.//",
        "https:\\\\",
        "https;//",
        "://",
        "//",
        "",
        "https://https://",
        "https://http//",
        " https://",
        "example.org/https://",
    ];
    let users = ["user", "us.er", ""];
    let odd = [
        "", "/", "//", "://", "@", "%40", "%2F", "%", ":", "?", "#", "\\", " ", "\t", "[", "]", ".", "é", "&", "/@",
        "@/", "?/", "/?", "%40/", ":80/", "\u{ff0f}", "\u{ff1f}", "\u{ff03}",
    ];
    let marks = [(":", "@"), ("%3A", "%40"), ("\u{ff1a}", "\u{ff20}"), ("%EF%BC%9A", "%EF%BC%A0")];
    let hosts = ["files.example.com:8443", "[::1]", ""];
    let ends = ["", "/a.cia", "/a%40b:c?q=x@y"];
    for start in starts {
        for (user, odd) in users.iter().flat_map(|user| odd.map(|odd| (user, odd))) {
            for (host, end) in hosts.iter().flat_map(|host| ends.map(|end| (host, end))) {
                for (colon, at) in marks {
                    let typed = format!("{start}{user}{colon}left{odd}right{at}{host}{end}");
                    let link = &check(&typed, &Own::default()).unwrap()[0].link;
                    for link in [&typed, link] {
                        let (file, host) = (shown_file(link).unwrap_or_default(), shown_site(link).unwrap_or_default());
                        for part in ["left", "right"] {
                            assert!(!logged(link).contains(part), "{link:?} shows {}", logged(link));
                            assert!(!file.contains(part) && !host.contains(part), "{link:?} names {host} {file}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_file_is_named_unless_that_may_be_a_password() {
    let cases = [
        ("http://example.com/dl/My%20App.3dsx?raw=1", Some("My App.3dsx")),
        ("https://example.org/pkg/a@1.2.cia", Some("a@1.2.cia")),
        ("http://example.org:8080/pkg@1.2.3/a.cia", Some("a.cia")),
        ("http://https//user:pass@host/a.cia", Some("a.cia")),
        ("http://https//user:pass@host", None),
        ("http://https//user:pass@host/", None),
        ("https://user:80/secret@host", None),
        ("https://user:80/pa@secret%40host", None),
        ("http://https//user:pass", None),
        ("https://user:pa/ss@host/f", None),
    ];
    for (link, wanted) in cases {
        assert_eq!(shown_file(link).as_deref(), wanted, "{link}");
    }
}
