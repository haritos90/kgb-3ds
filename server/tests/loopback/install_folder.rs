//! `!install` is an ordinary name now.

use std::fs;

use server::platform::Titles;
use server::state::Kind;

use crate::fixture::{Fixture, cia, ranged, ticket};

/// What a request answers: its status and body.
fn answer(fixture: &Fixture, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> (u16, String) {
    let response = fixture.call(method, path, headers, body);
    (response.status, response.text().to_string())
}

/// A request and its status at a missing path.
struct Read<'a> {
    method: &'a str,
    headers: &'a [(&'a str, &'a str)],
    status: u16,
}

/// Whether no install ran or waits, and no title arrived.
fn is_nothing_installed(fixture: &Fixture) -> bool {
    let is_install = |kind: Kind| matches!(kind, Kind::Install | Kind::Queued);
    fixture.state.finished_installs().is_empty()
        && !fixture.state.transfers().iter().any(|transfer| is_install(transfer.job().kind))
        && fixture.system.titles(false).unwrap().is_empty()
}

#[test]
fn no_listing_shows_the_old_folder() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("MKCOL", "/d", &[], b"").status, 201);
    let listings = [
        fixture.call("GET", "/:api/ls?path=/", &[], b""),
        fixture.call("GET", "/", &[], b""),
        fixture.call("GET", "/:api/tree?path=/&depth=1", &[], b""),
        fixture.call("PROPFIND", "/", &[("Depth", "1")], b""),
    ];
    for listing in listings {
        assert!(listing.text().contains("/d") || listing.text().contains("\"d\""), "{}", listing.text());
        assert!(!listing.text().contains("!install"), "{}", listing.text());
    }
}

#[test]
fn a_client_asking_for_the_old_folder_is_answered_as_for_any_missing_path() {
    let fixture = Fixture::new();
    let package = cia(0x0004000000056300, 1000);
    assert_eq!(fixture.call("PUT", "/pkg.cia", &[], &package).status, 201);
    // The old name answers as a free name does.
    let same = |method: &str, headers: &[(&str, &str)], body: &[u8], old: &str, new: &str| {
        let asked = answer(&fixture, method, old, headers, body);
        assert_eq!(asked, answer(&fixture, method, new, headers, body), "{method} {old}");
        asked.0
    };
    let reads = [
        Read { method: "PROPFIND", headers: &[("Depth", "0")], status: 404 },
        Read { method: "PROPFIND", headers: &[("Depth", "1")], status: 404 },
        Read { method: "GET", headers: &[], status: 404 },
        Read { method: "HEAD", headers: &[], status: 404 },
        Read { method: "OPTIONS", headers: &[], status: 200 },
        Read { method: "DELETE", headers: &[], status: 404 },
    ];
    for Read { method, headers, status } in reads {
        assert_eq!(same(method, headers, b"", "/!install", "/nowhere"), status, "{method} the folder");
        assert_eq!(same(method, headers, b"", "/!install/a.cia", "/nowhere/a.cia"), status, "{method} a file in it");
    }
    assert_eq!(same("PUT", &[], &package, "/!install/a.cia", "/nowhere/a.cia"), 409);
    for method in ["COPY", "MOVE"] {
        let into =
            |name: &str| answer(&fixture, method, "/pkg.cia", &[("Destination", &format!("/{name}/a.cia"))], b"");
        assert_eq!(into("!install"), into("nowhere"), "{method} into the folder");
        assert_eq!(into("!install").0, 409, "{method} into the folder");
        let out_of =
            |name: &str| answer(&fixture, method, &format!("/{name}/a.cia"), &[("Destination", "/other.cia")], b"");
        assert_eq!(out_of("!install"), out_of("nowhere"), "{method} out of the folder");
        assert_eq!(out_of("!install").0, 404, "{method} out of the folder");
    }
    assert!(!fixture.root.join("!install").exists() && fixture.root.join("pkg.cia").exists());
    assert!(is_nothing_installed(&fixture));
}

#[test]
fn a_folder_of_the_old_name_is_made_and_filled_like_any_other() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("MKCOL", "/!install", &[], b"").status, 201);
    let package = cia(0x0004000000056400, 1000);
    assert_eq!(fixture.call("PUT", "/!install/a.cia", &[], &package).status, 201);
    assert_eq!(fixture.call("PUT", "/!install/b.tik", &[], &ticket(0x0004000000056500)).status, 201);
    let all = cia(0x0004000000056600, 300_000);
    assert_eq!(ranged(&fixture, "/!install/c.cia", &all, 0, 100_000).status, 202);
    assert_eq!(ranged(&fixture, "/!install/c.cia", &all, 100_000, all.len()).status, 201);
    assert_eq!(fs::read(fixture.root.join("!install/a.cia")).unwrap(), package);
    assert_eq!(fs::read(fixture.root.join("!install/c.cia")).unwrap(), all);
    assert!(is_nothing_installed(&fixture));
    for listing in [
        fixture.call("GET", "/:api/ls?path=/!install", &[], b""),
        fixture.call("PROPFIND", "/!install", &[("Depth", "1")], b""),
    ] {
        assert!(listing.text().contains("a.cia") && listing.text().contains("b.tik"), "{}", listing.text());
    }
    assert!(fixture.call("GET", "/:api/ls?path=/", &[], b"").text().contains("\"name\":\"!install\",\"dir\":true"));
    assert_eq!(fixture.call("DELETE", "/!install/a.cia", &[], b"").status, 204);
    assert_eq!(fixture.call("GET", "/!install/a.cia", &[], b"").status, 404);
    assert_eq!(fixture.call("MKCOL", "/!install", &[], b"").status, 405);
}

#[test]
fn copying_or_moving_a_package_only_stores_it() {
    let fixture = Fixture::new();
    let package = cia(0x0004000000056700, 1000);
    let license = ticket(0x0004000000056800);
    assert_eq!(fixture.call("PUT", "/pkg.cia", &[], &package).status, 201);
    assert_eq!(fixture.call("PUT", "/pkg.tik", &[], &license).status, 201);
    for folder in ["/apps", "/!install"] {
        assert_eq!(fixture.call("MKCOL", folder, &[], b"").status, 201);
    }
    let asks = [
        ("COPY", "/pkg.cia", "/apps/copy.cia"),
        ("COPY", "/pkg.cia", "/!install/copy.cia"),
        ("COPY", "/pkg.tik", "/copy.tik"),
        ("MOVE", "/pkg.tik", "/!install/moved.tik"),
        ("MOVE", "/pkg.cia", "/apps/moved.cia"),
    ];
    for (method, from, to) in asks {
        let done = fixture.call(method, from, &[("Destination", to)], b"");
        assert_eq!(done.status, 201, "{method} {from} {to}: {}", done.text());
        assert!(!done.text().contains("queued"), "{method} {to}: {}", done.text());
    }
    for stored in ["apps/copy.cia", "!install/copy.cia", "apps/moved.cia"] {
        assert_eq!(fs::read(fixture.root.join(stored)).unwrap(), package, "{stored}");
    }
    for stored in ["copy.tik", "!install/moved.tik"] {
        assert_eq!(fs::read(fixture.root.join(stored)).unwrap(), license, "{stored}");
    }
    assert!(!fixture.root.join("pkg.cia").exists() && !fixture.root.join("pkg.tik").exists());
    assert!(is_nothing_installed(&fixture));
}
