//! Conditional requests: tags, dates and uploads that must not replace.

use std::fs;

use crate::fixture::Fixture;

const NEW_ONLY: [(&str, &str); 1] = [("If-None-Match", "*")];

#[test]
fn an_upload_that_must_not_replace_leaves_the_old_file() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("PUT", "/new.txt", &NEW_ONLY, b"first").status, 201);
    for path in ["/new.txt", "/NEW.TXT"] {
        let refused = fixture.call("PUT", path, &NEW_ONLY, b"second");
        assert_eq!(refused.status, 412, "{path}: {}", refused.text());
    }
    let mut client = fixture.connect();
    client.send(
        b"PUT /new.txt HTTP/1.1\r\nHost: x\r\nIf-None-Match: *\r\nContent-Length: 4\r\nExpect: 100-continue\r\n\r\n",
    );
    assert_eq!(client.response(false).status, 412);
    let names: Vec<_> = fs::read_dir(&fixture.root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    let uploaded: Vec<_> =
        names.iter().filter(|name| name.to_string_lossy().to_lowercase().contains("new.txt")).collect();
    assert_eq!(uploaded, ["new.txt"]);
    assert_eq!(fs::read(fixture.root.join("new.txt")).unwrap(), b"first");
    assert_eq!(fixture.call("PUT", "/new.txt", &[], b"third").status, 204);
    assert_eq!(fs::read(fixture.root.join("new.txt")).unwrap(), b"third");
}

#[test]
fn downloads_carry_a_tag_that_conditions_check() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("PUT", "/v.txt", &[], b"one").status, 201);
    let first = fixture.call("GET", "/v.txt", &[], b"");
    let (tag, date) = (first.headers["etag"].clone(), first.headers["last-modified"].clone());
    assert_eq!(first.headers["cache-control"], "no-cache");
    for asked in [("If-None-Match", tag.as_str()), ("If-Modified-Since", date.as_str())] {
        let same = fixture.call("GET", "/v.txt", &[asked], b"");
        assert_eq!((same.status, same.body.len()), (304, 0), "{asked:?}");
    }
    assert_eq!(fixture.call("PUT", "/v.txt", &[], b"second").status, 204);
    let stale = fixture.call("GET", "/v.txt", &[("Range", "bytes=0-1"), ("If-Range", &tag)], b"");
    assert_eq!((stale.status, stale.text()), (200, "second"));
    let fresh = stale.headers["etag"].clone();
    assert_ne!(fresh, tag);
    let part = fixture.call("GET", "/v.txt", &[("Range", "bytes=0-1"), ("If-Range", &fresh)], b"");
    assert_eq!((part.status, part.text()), (206, "se"));
    assert_eq!(fixture.call("PUT", "/v.txt", &[("If-Match", &tag)], b"lost").status, 412);
    assert_eq!(fixture.call("PUT", "/v.txt", &[("If-Match", &fresh)], b"kept").status, 204);
    assert_eq!(fs::read(fixture.root.join("v.txt")).unwrap(), b"kept");
    let listed = fixture.call("PROPFIND", "/v.txt", &[("Depth", "0")], b"");
    assert!(listed.text().contains("<D:getetag>&quot;"), "{}", listed.text());
}
