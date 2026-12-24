//! Files over WebDAV: methods, ranges, uploads and resumes.

use std::fs;
use std::net::Shutdown;
use std::sync::mpsc;
use std::time::Duration;

use server::config::Settings;
use server::host::HostSystem;
use server::platform::Space;
use server::state::Kind;

use crate::fixture::{Client, Fixture, hung_up, interrupted, ranged, received, spawn, wait_until};

#[test]
fn refused_requests_keep_the_connection() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    let missing = client.request("GET", "/none.txt", &[], b"");
    assert_eq!((missing.status, missing.headers.get("connection")), (404, None));
    assert_eq!(client.request("MKCOL", "/missing/sub", &[], b"").status, 409);
    assert_eq!(client.request("MKCOL", "/folder", &[], b"").status, 201);
    assert_eq!(client.request("MKCOL", "/folder", &[], b"").status, 405);
    let removed = client.request("DELETE", "/folder", &[], b"");
    assert_eq!((removed.status, removed.headers.get("content-length")), (204, None));
}

#[test]
fn ranges_the_server_does_not_honour_give_the_whole_file() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    assert_eq!(client.request("PUT", "/a.txt", &[], b"0123456789").status, 201);
    for range in ["bytes=0-1,3-4", "items=1-2", "bytes=x-"] {
        let get = client.request("GET", "/a.txt", &[("Range", range)], b"");
        assert_eq!((get.status, get.text()), (200, "0123456789"), "{range}");
    }
}

#[test]
fn file_methods_ranges_and_metadata() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    let options = client.request("OPTIONS", "/", &[], b"");
    assert_eq!(options.status, 200);
    assert_eq!(options.headers["dav"], "1, 2");
    assert!(options.headers["allow"].contains("PROPPATCH"));
    assert_eq!(client.request("MKCOL", "/folder", &[], b"").status, 201);
    assert_eq!(client.request("PUT", "/folder/a.txt", &[], b"0123456789").status, 201);
    let get = client.request("GET", "/folder/a.txt", &[], b"");
    assert_eq!(get.body, b"0123456789");
    assert_eq!(get.headers["content-length"], "10");
    assert!(get.headers.contains_key("last-modified"));
    let head = client.request("HEAD", "/folder/a.txt", &[], b"");
    assert_eq!(head.status, 200);
    assert_eq!(head.headers["content-length"], "10");
    assert_eq!(head.body, [] as [u8; 0]);
    for (range, body) in [("bytes=2-4", "234"), ("bytes=7-", "789"), ("bytes=-2", "89")] {
        let get = client.request("GET", "/folder/a.txt", &[("Range", range)], b"");
        assert_eq!(get.status, 206);
        assert_eq!(get.text(), body);
        assert!(get.headers["content-range"].ends_with("/10"));
    }
    assert_eq!(client.request("GET", "/folder/a.txt", &[("Range", "bytes=10-")], b"").status, 416);
    assert_eq!(client.request("PUT", "/folder/a.txt", &[], b"replacement").status, 204);
    assert_eq!(client.request("PUT", "/folder/a%20b.txt", &[], b"ok").status, 201);
    let dl = client.request("GET", "/folder/a%20b.txt?dl=1", &[], b"");
    assert!(dl.headers["content-disposition"].contains("UTF-8''a%20b.txt"));
    assert_eq!(
        client.request("COPY", "/folder/a.txt", &[("Destination", "http://localhost/folder/b.txt")], b"").status,
        201
    );
    assert_eq!(client.request("MOVE", "/folder/b.txt", &[("Destination", "/folder/c.txt")], b"").status, 201);
    assert_eq!(client.request("COPY", "/folder", &[("Destination", "/copied")], b"").status, 201);
    assert_eq!(client.request("GET", "/copied/c.txt", &[], b"").text(), "replacement");
    assert_eq!(client.request("DELETE", "/copied", &[], b"").status, 204);
    assert_eq!(fixture.call("GET", "/copied/c.txt", &[], b"").status, 404);
    assert_eq!(fixture.call("MKCOL", "/folder", &[], b"").status, 405);
    assert_eq!(fixture.call("MKCOL", "/missing/sub", &[], b"").status, 409);
    assert_eq!(fixture.call("MKCOL", "/body", &[], b"x").status, 415);
    assert_eq!(fixture.call("DELETE", "/", &[], b"").status, 403);
    assert_eq!(fixture.call("PUT", "/missing/file", &[], b"x").status, 409);
    assert_eq!(
        fixture.call("COPY", "/folder/a.txt", &[("Destination", "/folder/c.txt"), ("Overwrite", "F")], b"").status,
        412
    );
    assert_eq!(fixture.call("COPY", "/folder/a.txt", &[("Destination", "/folder/c.txt")], b"").status, 204);
    assert_eq!(fixture.call("MOVE", "/folder/a.txt", &[("Destination", "/folder/a.txt")], b"").status, 403);
    assert_eq!(fixture.call("COPY", "/folder", &[("Destination", "/folder/child")], b"").status, 403);
    assert_eq!(fixture.call("MOVE", "/folder/a.txt", &[("Destination", "/")], b"").status, 403);
    assert_eq!(fixture.call("COPY", "/folder/a.txt", &[("Destination", "/folder")], b"").status, 403);
    assert!(fixture.root.join("folder/a.txt").exists());
}

#[test]
fn card_files_open_apart_from_the_server() {
    let fixture = Fixture::new();
    let files = [
        ("/page.html", true),
        ("/page.HTM", true),
        ("/drawing.svg", true),
        ("/feed.xml", true),
        ("/photo.png", false),
        ("/notes.txt", false),
    ];
    for (name, is_active) in files {
        assert_eq!(fixture.call("PUT", name, &[], b"<script>fetch('/:api/info')</script>").status, 201);
        let got = fixture.call("GET", name, &[], b"");
        assert_eq!(got.headers["x-content-type-options"], "nosniff", "{name}");
        let policy = got.headers.get("content-security-policy").map(String::as_str);
        assert_eq!(policy.is_some_and(|policy| policy.starts_with("sandbox;")), is_active, "{name}: {policy:?}");
    }
}

#[test]
fn a_name_in_another_case_is_the_same_place() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("MKCOL", "/Saves", &[], b"").status, 201);
    assert_eq!(fixture.call("PUT", "/Saves/a.txt", &[], b"kept").status, 201);
    assert_eq!(fixture.call("COPY", "/Saves", &[("Destination", "/saves")], b"").status, 403);
    assert_eq!(fixture.call("COPY", "/Saves", &[("Destination", "/SAVES/inner")], b"").status, 403);
    assert_eq!(fixture.call("MOVE", "/Saves", &[("Destination", "/SAVES/inner")], b"").status, 403);
    assert_eq!(fixture.call("MOVE", "/Saves", &[("Destination", "/saves")], b"").status, 201);
    assert_eq!(fixture.call("GET", "/saves/a.txt", &[], b"").body, b"kept");
    let names: Vec<_> = fs::read_dir(&fixture.root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(names.iter().any(|name| name == "saves") && !names.iter().any(|name| name == "Saves"), "{names:?}");
    assert_eq!(
        fixture.call("MOVE", "/saves/a.txt", &[("Destination", "/saves/A.TXT"), ("Overwrite", "F")], b"").status,
        201
    );
    assert_eq!(fixture.call("GET", "/saves/A.TXT", &[], b"").body, b"kept");
}

#[test]
fn dav_properties_and_fake_locks() {
    let fixture = Fixture::new();
    fixture.call("MKCOL", "/d", &[], b"");
    fixture.call("PUT", "/d/a%26b.txt", &[], b"hi");
    let response = fixture.call("PROPFIND", "/", &[("Depth", "1")], b"<ignored/>");
    assert_eq!(response.status, 207);
    assert_eq!(response.headers["transfer-encoding"], "chunked");
    assert!(!response.text().contains("!install"), "{}", response.text());
    assert!(!response.text().contains("a&amp;b"));
    assert!(response.text().contains("quota-available-bytes"));
    for every_level in [&[][..], &[("Depth", "infinity")]] {
        let refused = fixture.call("PROPFIND", "/", every_level, b"");
        assert!(refused.status == 403 && refused.text().contains("propfind-finite-depth"));
    }
    let response = fixture.call("PROPFIND", "/d", &[("Depth", "1")], b"");
    assert!(response.text().contains("a&amp;b.txt"));
    assert!(response.text().contains("<D:getcontentlength>2"));
    let response = fixture.call("PROPFIND", "/d", &[("Depth", "0")], b"");
    assert!(!response.text().contains("a&amp;b"));
    assert!(response.text().contains("<D:getlastmodified>"));
    let patch = fixture.call("PROPPATCH", "/d", &[], br#"<D:propertyupdate xmlns:D="DAV:" xmlns:Z="urn:test"><D:set><D:prop><Z:label>hello</Z:label><Z:other/></D:prop></D:set></D:propertyupdate>"#);
    assert_eq!(patch.status, 207);
    assert!(patch.text().contains("<Z:label>hello</Z:label>"));
    assert!(patch.text().contains("xmlns:Z=\"urn:test\""));
    let lock = fixture.call("LOCK", "/d/empty", &[], b"<lockinfo/>");
    assert_eq!(lock.status, 201);
    assert!(lock.headers["lock-token"].starts_with("<opaquelocktoken:"));
    assert!(lock.text().contains("lockdiscovery"));
    assert_eq!(fixture.call("LOCK", "/d/empty", &[], b"").status, 200);
    assert_eq!(fixture.call("UNLOCK", "/d/empty", &[], b"").status, 204);
    assert_eq!(fixture.call("GET", "/d/empty", &[], b"").body, b"");
    assert_eq!(fixture.call("LOCK", "/missing/x", &[], b"").status, 409);
}

#[test]
fn path_rejections_discard_and_space_checks() {
    let fixture = Fixture::new();
    for path in ["/../escape", "/%2e%2e/escape", "/a%00b", "/a%5Cb", "/%zz", "/:api/ls?path=%2F..%2F"] {
        assert_eq!(fixture.call("GET", path, &[], b"").status, 400, "{path}");
    }
    for path in ["/._ignored", "/.DS_Store", "/missing/._x"] {
        assert_eq!(fixture.call("PUT", path, &[], b"junk").status, 201);
    }
    assert!(!fixture.root.join("._ignored").exists());
    assert!(!fixture.root.join(".DS_Store").exists());
    assert!(!fixture.root.join("missing").exists());
    let fixture = Fixture::configured(
        &Settings { is_pin_enabled: false, ..Settings::default() },
        HostSystem::default(),
        Some(Space { free: 3, total: 10 }),
    );
    let mut client = fixture.connect();
    client.send(b"PUT /full HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nExpect: 100-continue\r\n\r\n");
    assert_eq!(client.response(false).status, 507);
    assert!(!fixture.root.join(".full.kgb-part").exists());
    let mut client = fixture.connect();
    client.send(b"PUT /full HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n0\r\n\r\n");
    assert_eq!(client.response(false).status, 507);
    assert!(!fixture.root.join(".full.kgb-part").exists());
}

#[test]
fn aborted_upload_cleans_part_and_preserves_target() {
    let fixture = Fixture::new();
    fixture.call("PUT", "/file", &[], b"original");
    let mut client = fixture.connect();
    client.send(b"PUT /file HTTP/1.1\r\nHost: x\r\nContent-Length: 1000000\r\n\r\npartial");
    wait_until(|| fixture.root.join(".file.kgb-part").exists());
    client.input.get_mut().0.shutdown(Shutdown::Both).unwrap();
    drop(client);
    wait_until(|| !fixture.root.join(".file.kgb-part").exists());
    assert_eq!(fs::read(fixture.root.join("file")).unwrap(), b"original");
}

#[test]
fn a_folder_an_upload_writes_into_is_not_deleted() {
    let fixture = Fixture::new();
    fixture.call("MKCOL", "/busy", &[], b"");
    let mut client = fixture.connect();
    client.send(b"PUT /busy/f0.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 100000\r\n\r\npartial");
    wait_until(|| fixture.root.join("busy/.f0.bin.kgb-part").exists());
    let refused = fixture.call("DELETE", "/busy", &[], b"");
    assert_eq!(refused.status, 409);
    assert!(refused.text().contains("Upload still running"), "{}", refused.text());
    assert_eq!(fixture.call("DELETE", "/busy/f0.bin", &[], b"").status, 404);
    client.send(&vec![7; 100_000 - 7]);
    assert_eq!(client.response(false).status, 201);
    assert_eq!(fixture.call("DELETE", "/busy", &[], b"").status, 204);
}

#[test]
fn four_parallel_uploads_preserve_every_byte() {
    let fixture = Fixture::new();
    let (send, receive) = mpsc::channel();
    for n in 0..4u8 {
        let port = fixture.server.port();
        let send = send.clone();
        spawn(move || {
            let body: Vec<_> = (0..1_200_123).map(|i| ((i + n as usize) % 251) as u8).collect();
            let mut client = Client::new(port);
            let put = client.request("PUT", &format!("/parallel{n}"), &[], &body);
            let get = client.request("GET", &format!("/parallel{n}"), &[], b"");
            send.send((put.status, get.body == body)).unwrap();
        });
    }
    for _ in 0..4 {
        assert_eq!(receive.recv_timeout(Duration::from_secs(15)).unwrap(), (201, true));
    }
    assert_eq!(fixture.state.received_bytes(), 4 * 1_200_123);
    assert_eq!(fixture.state.sent_bytes(), 4 * 1_200_123);
}

#[test]
fn cancel_one_transfer_by_id() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    client.send(b"PUT /cancel HTTP/1.1\r\nHost: x\r\nContent-Length: 100000\r\n\r\na");
    wait_until(|| fixture.state.transfers().iter().any(|transfer| transfer.job().kind == Kind::Upload));
    let id = fixture.state.transfers()[0].id();
    assert_eq!(
        fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").text(),
        "{\"cancelled\":1,\"skipped\":0}"
    );
    client.send(b"b");
    assert_eq!(client.response(false).status, 409);
    assert!(!fixture.root.join(".cancel.kgb-part").exists());
    // A cancel ends a resumable upload too: nothing is kept.
    let all = vec![5u8; 300_000];
    assert_eq!(ranged(&fixture, "/kept.bin", &all, 0, 100_000).status, 202);
    let before = fixture.state.received_bytes();
    let mut stalled = interrupted(&fixture, "/kept.bin", &all, 100_000, 20_000, false);
    wait_until(|| fixture.state.received_bytes() >= before + 20_000);
    let id = fixture.state.transfers()[0].id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
    stalled.send(b"c");
    assert_eq!(stalled.response(false).status, 409);
    assert!(!fixture.root.join(".kept.bin.kgb-part").exists() && !fixture.root.join("kept.bin").exists());
    let logged = fixture.logged();
    let stops = ["PUT /cancel: cancelled, nothing kept", "PUT /kept.bin: cancelled, nothing kept"];
    assert!(stops.iter().all(|stop| logged.iter().any(|line| line == stop)), "{logged:?}");
    assert!(!logged.iter().any(|line| line.ends_with(" 409")), "{logged:?}");
}

#[test]
fn resumable_upload_survives_drops() {
    let fixture = Fixture::new();
    let all: Vec<u8> = (0..300_000u32).map(|n| (n % 253) as u8).collect();
    let first = ranged(&fixture, "/big.bin", &all, 0, 100_000);
    assert_eq!(first.status, 202);
    assert!(first.text().contains("\"received\":100000"));
    assert!(!fixture.root.join("big.bin").exists());
    hung_up(&fixture, "/big.bin", &all, 100_000, 50_000);
    assert_eq!(received(&fixture, "/big.bin"), 150_000);
    assert_eq!(ranged(&fixture, "/big.bin", &all, 100_000, 300_000).status, 416);
    let before = fixture.state.received_bytes();
    let stalled = interrupted(&fixture, "/big.bin", &all, 150_000, 25_000, false);
    wait_until(|| fixture.state.received_bytes() >= before + 25_000);
    assert_eq!(received(&fixture, "/big.bin"), 175_000);
    drop(stalled);
    assert_eq!(ranged(&fixture, "/big.bin", &all, 175_000, 300_000).status, 201);
    assert_eq!(fs::read(fixture.root.join("big.bin")).unwrap(), all);
    assert!(!fixture.root.join(".big.bin.kgb-part").exists());
    assert_eq!(received(&fixture, "/big.bin"), 0);
    ranged(&fixture, "/gone.bin", &all, 0, 1000);
    assert_eq!(fixture.call("DELETE", "/:api/part?path=/gone.bin", &[], b"").status, 204);
    assert!(!fixture.root.join(".gone.bin.kgb-part").exists());
    let bad = fixture.call("PUT", "/x.bin", &[("Content-Range", "bytes 5-2/10")], b"abcd");
    assert_eq!(bad.status, 400);
    fs::write(fixture.root.join(".crash.bin.kgb-part"), vec![0u8; 1000]).unwrap();
    let response = fixture.call("GET", "/:api/part?path=/crash.bin&size=2000", &[], b"");
    assert!(response.text().contains("\"received\":0"));
    assert_eq!(ranged(&fixture, "/crash.bin", &vec![0u8; 2000], 1000, 2000).status, 416);
    let response = fixture.call("GET", "/:api/part?path=/crash.bin&size=1000", &[], b"");
    assert!(response.text().contains("\"received\":0"));
    assert_eq!(fixture.call("DELETE", "/:api/part?path=/crash.bin", &[], b"").status, 204);
    assert!(fixture.root.join(".crash.bin.kgb-part").exists(), "no upload holds it");
}
