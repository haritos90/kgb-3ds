//! What the network may write under the system keyboard.

use std::fs;

use crate::fixture::{Ask, Fixture, ask, ranged, received, wait_until};

const TO_MOVED: &[(&str, &str)] = &[("Destination", "/moved.txt")];
const TO_COPIED: &[(&str, &str)] = &[("Destination", "/copied.txt")];
/// Changes of the card, with the status each ends in.
const CHANGES: [(Ask<'static>, u16); 7] = [
    (ask("PUT", "/new.txt", &[], b"new"), 201),
    (ask("PUT", "/old.txt", &[], b"newer"), 204),
    (ask("MKCOL", "/folder", &[], b""), 201),
    (ask("COPY", "/old.txt", TO_COPIED, b""), 201),
    (ask("MOVE", "/old.txt", TO_MOVED, b""), 201),
    (ask("DELETE", "/moved.txt", &[], b""), 204),
    (ask("LOCK", "/lock.txt", &[], b""), 201),
];
const ORDERS: [Ask<'static>; 8] = [
    ask("PUT", "/:api/install/a.cia", &[], b"cia"),
    ask("POST", "/:api/install?path=/a.cia", &[], b""),
    ask("POST", "/:api/install", &[], b"http://192.168.1.21/a.cia"),
    ask("POST", "/:api/extract?path=/a.zip", &[], b""),
    ask("POST", "/:api/backup?id=0004000000126300", &[], b""),
    ask("POST", "/:api/undo/restore?id=1", &[], b""),
    ask("POST", "/:api/undo/forget?id=1", &[], b""),
    ask("PUT", "/:api/install/a.3dsx", &[], b"3dsx"),
];

fn names(fixture: &Fixture) -> Vec<String> {
    let entries = fs::read_dir(&fixture.root).unwrap();
    let mut names: Vec<String> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn nothing_is_written_under_the_system_keyboard_and_the_answer_says_why() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("old.txt"), "old").unwrap();
    let before = names(&fixture);
    let open = fixture.state.open_keyboard().expect("nothing writes");
    for request in CHANGES.iter().map(|(request, _)| request).chain(&ORDERS) {
        let (path, reply) = (request.path, fixture.call(request.method, request.path, request.headers, request.body));
        assert_eq!(reply.status, 503, "{path}: {}", reply.text());
        assert!(reply.text().contains("System keyboard is open"), "{path}: {}", reply.text());
        assert!(reply.text().to_lowercase().contains("close it on the console first"), "{path}: {}", reply.text());
        if path.starts_with("/:api/") {
            assert!(reply.text().contains(r#""code":"keyboard_open""#), "{path}: {}", reply.text());
        }
    }
    assert_eq!(names(&fixture), before);
    assert!(fixture.state.transfers().is_empty() && fixture.state.finished().is_empty());
    assert_eq!(fixture.call("GET", "/old.txt", &[], b"").text(), "old", "reading goes on");
    drop(open);
    for (request, status) in CHANGES {
        let reply = fixture.call(request.method, request.path, request.headers, request.body);
        assert_eq!(reply.status, status, "{} {}: {}", request.method, request.path, reply.text());
    }
}

#[test]
fn the_system_keyboard_stays_shut_while_an_upload_comes_in() {
    let fixture = Fixture::new();
    let mut client = fixture.connect();
    client.send(b"PUT /slow.txt HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nab");
    wait_until(|| fixture.state.is_writing());
    assert!(fixture.state.open_keyboard().is_none());
    client.send(b"cd");
    assert_eq!(client.response(false).status, 201);
    assert!(fixture.state.open_keyboard().is_some());
}

#[test]
fn a_paused_upload_refused_under_the_keyboard_goes_on_after_it() {
    let (fixture, all) = (Fixture::new(), b"abcdef");
    assert_eq!(ranged(&fixture, "/paused.txt", all, 0, 3).status, 202);
    let open = fixture.state.open_keyboard().expect("a paused upload writes nothing");
    assert_eq!(ranged(&fixture, "/paused.txt", all, 3, 6).status, 503);
    assert_eq!(received(&fixture, "/paused.txt"), 3, "what came is kept");
    drop(open);
    assert_eq!(ranged(&fixture, "/paused.txt", all, 3, 6).status, 201);
    assert_eq!(fs::read(fixture.root.join("paused.txt")).unwrap(), all);
}
