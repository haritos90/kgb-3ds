//! What the network may write under the system keyboard.

use std::path::Path;
use std::sync::mpsc::channel;
use std::{fs, io, thread};

use server::period::WRITE_GAP;
use server::state::OpenKeyboard;
use server::undo;

use crate::fixture::{Ask, Fixture, ask, cia, ranged, received, wait_until};
use crate::waiting::{PATIENCE, is_silent};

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
const ORDERS: [Ask<'static>; 9] = [
    ask("PUT", "/:api/install/a.cia", &[], b"cia"),
    ask("POST", "/:api/install?path=/a.cia", &[], b""),
    ask("POST", "/:api/install", &[], b"http://192.168.1.21/a.cia"),
    ask("POST", "/:api/extract?path=/a.zip", &[], b""),
    ask("POST", "/:api/backup?id=0004000000126300", &[], b""),
    ask("POST", "/:api/undo/restore?id=1", &[], b""),
    ask("POST", "/:api/undo/forget?id=1", &[], b""),
    ask("PUT", "/:api/install/a.3dsx", &[], b"3dsx"),
    ask("DELETE", TITLE, &[], b""),
];
const TITLE: &str = "/:api/titles/0004000000055D00?media=sd";
const TITLE_ID: u64 = 0x0004_0000_0005_5D00;

/// What the card and the installer's folder hold.
fn names(fixture: &Fixture) -> Vec<String> {
    let listed = |folder: &Path| -> io::Result<Vec<String>> {
        fs::read_dir(folder)?.map(|entry| Ok(entry?.path().display().to_string())).collect()
    };
    let mut names = listed(&fixture.root).unwrap();
    // The installer makes its folder when it first needs it.
    names.extend(listed(&fixture.root.join("3ds/kgb/queue")).unwrap_or_default());
    names.sort();
    names
}

/// Opens the keyboard long after the last request that wrote.
fn opened(fixture: &Fixture) -> OpenKeyboard {
    fixture.state.hold_clock(Some(fixture.state.now() + WRITE_GAP));
    fixture.state.open_keyboard().unwrap()
}

#[test]
fn nothing_is_written_under_the_system_keyboard_and_the_answer_says_why() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("old.txt"), "old").unwrap();
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &cia(TITLE_ID, 1000)).status, 201);
    let ended = fixture.state.finished().len();
    let before = names(&fixture);
    let open = opened(&fixture);
    for request in CHANGES.iter().map(|(request, _)| request).chain(&ORDERS) {
        let (path, reply) = (request.path, fixture.call(request.method, request.path, request.headers, request.body));
        assert_eq!(reply.status, 503, "{path}: {}", reply.text());
        assert_eq!(reply.headers.get("retry-after").map(String::as_str), Some("15"), "{path}");
        assert!(reply.text().contains("System keyboard is open"), "{path}: {}", reply.text());
        assert!(reply.text().to_lowercase().contains("close it on the console first"), "{path}: {}", reply.text());
        if path.starts_with("/:api/") {
            assert!(reply.text().contains(r#""code":"keyboard_open""#), "{path}: {}", reply.text());
        }
    }
    assert_eq!(names(&fixture), before);
    assert!(fixture.state.transfers().is_empty() && fixture.state.finished().len() == ended);
    assert_eq!(fixture.call("GET", "/old.txt", &[], b"").text(), "old", "reading goes on");
    drop(open);
    for (request, status) in CHANGES {
        let reply = fixture.call(request.method, request.path, request.headers, request.body);
        assert_eq!(reply.status, status, "{} {}: {}", request.method, request.path, reply.text());
    }
    assert_eq!(fixture.call("DELETE", TITLE, &[], b"").status, 204, "the title was still there");
}

#[test]
fn the_log_tells_of_the_first_refusal_under_each_keyboard() {
    let fixture = Fixture::new();
    let mut told = Vec::new();
    for name in ["first", "second"] {
        let open = opened(&fixture);
        for try_ in 1..=3 {
            assert_eq!(fixture.call("PUT", &format!("/{name}-{try_}.txt"), &[], b"new").status, 503);
        }
        drop(open);
        told.push(format!("ANSWER PUT /{name}-1.txt: system keyboard is open"));
    }
    let mut logged = fixture.logged_at_rest();
    logged.retain(|line| line.contains("system keyboard"));
    assert_eq!(logged, told);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn the_undo_list_is_read_while_clearing_waits_for_the_keyboard() {
    let fixture = &Fixture::new();
    fs::write(fixture.root.join("old.txt"), "old").unwrap();
    assert_eq!(fixture.call("DELETE", "/old.txt", &[], b"").status, 204);
    let kept = || undo::entries(fixture.storages.as_ref(), &fixture.state).unwrap().len();
    assert_eq!(kept(), 1);
    let (tells, told) = channel();
    thread::scope(|scope| {
        let open = opened(fixture);
        scope.spawn(move || tells.send(undo::sweep(fixture.storages.as_ref(), &fixture.state, 0)).unwrap());
        assert!(is_silent(&told), "it cleared under the keyboard");
        let listed = fixture.call("GET", "/:api/undo", &[], b"");
        assert!(listed.status == 200 && listed.text().contains("/old.txt"), "{}", listed.text());
        drop(open);
        told.recv_timeout(PATIENCE).unwrap().unwrap();
    });
    assert_eq!(kept(), 0);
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
    assert!(fixture.state.open_keyboard().is_none(), "a copy may send its next file");
    drop(opened(&fixture));
}

#[test]
fn a_paused_upload_refused_under_the_keyboard_goes_on_after_it() {
    let (fixture, all) = (Fixture::new(), b"abcdef");
    assert_eq!(ranged(&fixture, "/paused.txt", all, 0, 3).status, 202);
    let open = opened(&fixture);
    assert_eq!(ranged(&fixture, "/paused.txt", all, 3, 6).status, 503);
    assert_eq!(received(&fixture, "/paused.txt"), 3, "what came is kept");
    // Who asks first sends no body that is refused.
    let asked = ["/:api/part?path=/paused.txt", "/:api/part?path=/new.txt", "/:api/install/new.cia"];
    let asks = || ["GET", "POST"].into_iter().flat_map(|method| asked.map(|path| (method, path)));
    let is_told = |(method, path)| fixture.call(method, path, &[], b"").text().ends_with(",\"keyboard_open\":true}");
    assert!(asks().all(is_told));
    drop(open);
    assert!(!asks().any(is_told));
    assert_eq!(ranged(&fixture, "/paused.txt", all, 3, 6).status, 201);
    assert_eq!(fs::read(fixture.root.join("paused.txt")).unwrap(), all);
}
