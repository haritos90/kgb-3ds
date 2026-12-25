//! WebDAV: other hosts, refused methods, locks and replacing.

use std::cell::RefCell;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use std::{fs, io, thread};

use server::config::Settings;
use server::host::{HostFs, HostSystem};
use server::paths;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::undo;

use crate::fixture::{Fixture, clusters, ranged, wait_until};

fn quiet() -> Settings {
    Settings { is_pin_enabled: false, ..Settings::default() }
}

#[test]
fn a_destination_on_another_server_is_refused() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("PUT", "/a.txt", &[], b"abc").status, 201);
    let elsewhere = fixture.call("COPY", "/a.txt", &[("Destination", "http://elsewhere:8080/b.txt")], b"");
    assert_eq!(elsewhere.status, 502);
    assert!(!fixture.root.join("b.txt").exists());
    let here = [("Destination", "http://LOCALHOST/b.txt")];
    assert_eq!(fixture.call("COPY", "/a.txt", &here, b"").status, 201);
}

#[test]
fn a_refused_method_names_those_allowed() {
    let fixture = Fixture::new();
    for method in ["POST", "BREW"] {
        let refused = fixture.call(method, "/", &[], b"");
        assert_eq!(refused.status, 405, "{method}");
        assert!(refused.headers["allow"].contains("PROPFIND"), "{method}");
    }
}

#[test]
fn a_refused_method_answers_like_other_errors_and_logs_nothing() {
    let fixture = Fixture::new();
    let json = fixture.call("BREW", "/", &[("Accept", "application/json")], b"");
    assert!(json.text().starts_with("{\"code\":\"method_not_allowed\","), "{}", json.text());
    assert_eq!(fixture.call("BREW", "/", &[], b"").text(), "Method not allowed, reload the page");
    assert_eq!(fixture.call("POST", "/a.txt", &[], b"").status, 405);
    let answered: Vec<String> =
        fixture.logged_at_rest().into_iter().filter(|line| line.starts_with("ANSWER")).collect();
    assert!(answered.is_empty(), "{answered:?}");
    assert_eq!(fixture.call("POST", "/:api/info", &[], b"").status, 405);
    let logged = fixture.logged_at_rest();
    assert!(logged.iter().any(|line| line.starts_with("ANSWER POST /:api/info")), "{logged:?}");
}

#[test]
fn every_json_error_names_its_failure_by_key() {
    let fixture = Fixture::new();
    let json = [("Accept", "application/json")];
    let asks = [
        ("GET", "/:api/ls?path=/missing", &[][..], "not_found"),
        ("GET", "/missing.txt", &json[..], "not_found"),
        ("DELETE", "/missing.txt", &json[..], "not_found"),
    ];
    for (method, path, headers, key) in asks {
        let refused = fixture.call(method, path, headers, b"");
        let code = format!("{{\"code\":\"{key}\",\"error\":");
        assert!(refused.status >= 400 && refused.text().starts_with(&code), "{method} {path}: {}", refused.text());
        assert!(refused.headers["content-type"].starts_with("application/json"), "{method} {path}");
    }
    let plain = fixture.call("GET", "/missing.txt", &[], b"");
    assert!(plain.status == 404 && !plain.text().starts_with('{'), "{}", plain.text());
}

#[test]
fn locks_make_no_junk_and_escape_their_tokens() {
    let fixture = Fixture::new();
    let lock = fixture.call("LOCK", "/._a", &[], b"<D:lockinfo xmlns:D=\"DAV:\"/>");
    assert!(lock.status < 300 && lock.text().contains("lockdiscovery"), "{}", lock.status);
    assert!(!fixture.root.join("._a").exists());
    assert_eq!(fixture.call("LOCK", "/new.txt", &[], b"").status, 201);
    assert!(fixture.root.join("new.txt").exists());
    let refresh = fixture.call("LOCK", "/new.txt", &[("If", "(<opaquelocktoken:a&b>)")], b"");
    assert!(refresh.text().contains("opaquelocktoken:a&amp;b"), "{}", refresh.text());
    let asked = fixture.call("PROPFIND", "/new.txt", &[("Depth", "0")], b"");
    assert!(asked.text().contains("<D:supportedlock>"), "{}", asked.text());
}

/// A card that refuses to land a new `/kept.txt`.
struct RefusingCard(HostFs);

impl Fs for RefusingCard {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let is_put_back = from.contains(".kgb-old") || from.starts_with("/3ds/kgb/undo/");
        if to == "/kept.txt" && !is_put_back {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.0.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }
}

#[test]
fn a_replacement_that_cannot_land_keeps_the_old_file() {
    let fixture = Fixture::over(&quiet(), HostSystem::default(), None, |fs| Arc::new(RefusingCard(fs)));
    fs::write(fixture.root.join("kept.txt"), b"old").unwrap();
    assert_eq!(fixture.call("PUT", "/src.txt", &[], b"new").status, 201);
    assert_eq!(fixture.call("PUT", "/kept.txt", &[], b"newer").status, 403);
    assert_eq!(fixture.call("MOVE", "/src.txt", &[("Destination", "/kept.txt")], b"").status, 403);
    assert_eq!(fs::read(fixture.root.join("kept.txt")).unwrap(), b"old");
    assert_eq!(fs::read(fixture.root.join("src.txt")).unwrap(), b"new");
    assert!(!fixture.root.join(".kept.txt.kgb-old").exists() && !fixture.root.join(".kept.txt.kgb-part").exists());
}

#[test]
fn a_copy_without_room_leaves_its_target() {
    let fixture = Fixture::configured(&quiet(), HostSystem::default(), Some(clusters(2)));
    fs::create_dir(fixture.root.join("two")).unwrap();
    fs::write(fixture.root.join("two/a"), [1; 60]).unwrap();
    fs::write(fixture.root.join("two/b"), [2; 60]).unwrap();
    fs::write(fixture.root.join("target.txt"), b"old").unwrap();
    assert_eq!(fixture.call("COPY", "/two", &[("Destination", "/target.txt")], b"").status, 507);
    assert_eq!(fs::read(fixture.root.join("target.txt")).unwrap(), b"old");
    assert_eq!(fixture.call("COPY", "/two/a", &[("Destination", "/target.txt")], b"").status, 204);
    assert_eq!(fs::read(fixture.root.join("target.txt")).unwrap(), [1; 60]);
    assert!(!fixture.root.join(".target.txt.kgb-copy").exists() && !fixture.root.join(".target.txt.kgb-old").exists());
}

#[test]
fn a_move_replaces_a_folder_with_its_contents() {
    let fixture = Fixture::new();
    for folder in ["/from", "/onto", "/onto/deep"] {
        assert_eq!(fixture.call("MKCOL", folder, &[], b"").status, 201);
    }
    assert_eq!(fixture.call("PUT", "/from/a.txt", &[], b"a").status, 201);
    assert_eq!(fixture.call("PUT", "/onto/deep/b.txt", &[], b"b").status, 201);
    assert_eq!(fixture.call("MOVE", "/from", &[("Destination", "/onto")], b"").status, 204);
    assert_eq!(fs::read(fixture.root.join("onto/a.txt")).unwrap(), b"a");
    assert!(!fixture.root.join("onto/deep").exists() && !fixture.root.join(".onto.kgb-old").exists());
}

#[test]
fn a_copy_or_move_onto_a_path_a_claim_holds_is_refused() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("PUT", "/a.txt", &[], b"abc").status, 201);
    for folder in ["/held", "/job"] {
        assert_eq!(fixture.call("MKCOL", folder, &[], b"").status, 201);
    }
    assert_eq!(fixture.call("PUT", "/held/Stra%C3%9Fe.txt", &[], b"kept").status, 201);
    let file_claim = fixture.state.claim("/held/b.txt", None, false).unwrap();
    let wide_claim = fixture.state.claim("/held/Stra\u{df}e.txt", None, false).unwrap();
    let folder_claim = fixture.state.claim("/job", None, false).unwrap();
    let blocked = ["/held/b.txt", "/HELD/B.TXT", "/held/STRASSE.TXT", "/held", "/HELD", "/job/out.txt", "/JOB/out.txt"];
    for method in ["COPY", "MOVE"] {
        for to in blocked {
            let reply = fixture.call(method, "/a.txt", &[("Destination", to), ("Accept", "application/json")], b"");
            assert_eq!(reply.status, 409, "{method} {to}: {}", reply.text());
            assert!(reply.text().contains("\"code\":\"upload_running\""), "{method} {to}: {}", reply.text());
        }
    }
    assert!(fixture.root.join("a.txt").exists() && !fixture.root.join("held/b.txt").exists());
    assert_eq!(fs::read(fixture.root.join("held/Stra\u{df}e.txt")).unwrap(), b"kept");
    let source = fixture.state.claim("/a.txt", None, false).unwrap();
    assert_eq!(fixture.call("MOVE", "/a.txt", &[("Destination", "/c.txt")], b"").status, 409);
    assert_eq!(fixture.call("MOVE", "/a.txt", &[("Destination", "/A.TXT")], b"").status, 409);
    assert_eq!(fixture.call("MOVE", "/held", &[("Destination", "/moved")], b"").status, 409);
    assert_eq!(fixture.call("COPY", "/a.txt", &[("Destination", "/c.txt")], b"").status, 201);
    drop((file_claim, wide_claim, folder_claim, source));
    assert_eq!(fixture.call("MOVE", "/a.txt", &[("Destination", "/held/b.txt")], b"").status, 201);
}

#[test]
fn a_refused_copy_onto_a_live_upload_leaves_target_and_undo_alone() {
    let fixture = Fixture::configured(&quiet(), HostSystem::default(), Some(clusters(1)));
    assert_eq!(fixture.call("MKCOL", "/held", &[], b"").status, 201);
    assert_eq!(fixture.call("PUT", "/big.bin", &[], &[7; 80]).status, 201);
    assert_eq!(fixture.call("PUT", "/old.bin", &[], &[3; 60]).status, 201);
    assert_eq!(fixture.call("DELETE", "/old.bin", &[], b"").status, 204);
    let undo_before = undo::entries(&HostFs::new(&fixture.root).unwrap(), &fixture.state).unwrap();
    assert_eq!(undo_before.len(), 1);
    let path = "/held/Stra\u{df}e.txt";
    let body = vec![b'x'; 40];
    let mut client = fixture.connect();
    client
        .send(format!("PUT {} HTTP/1.1\r\nHost: x\r\nContent-Length: 40\r\n\r\n", paths::href(path, false)).as_bytes());
    client.send(&body[..10]);
    wait_until(|| fixture.state.is_uploading_within(path));
    for to in ["/held/STRASSE.TXT", "/held"] {
        let reply = fixture.call("COPY", "/big.bin", &[("Destination", to), ("Accept", "application/json")], b"");
        assert_eq!(reply.status, 409, "{to}: {}", reply.text());
        assert!(reply.text().contains("\"code\":\"upload_running\""), "{to}: {}", reply.text());
    }
    let undo_after = undo::entries(&HostFs::new(&fixture.root).unwrap(), &fixture.state).unwrap();
    assert_eq!(undo_after.len(), 1);
    client.send(&body[10..]);
    assert_eq!(client.response(false).status, 201);
    assert_eq!(fs::read(fixture.root.join("held/Stra\u{df}e.txt")).unwrap(), body);
}

/// What `PausingCard` watches to give no free space.
const NO_SPACE: &str = "space";

/// Pauses one create, mkdir or rename to `watch`.
struct PausingCard {
    fs: HostFs,
    watch: String,
    entered: Mutex<Option<mpsc::Sender<()>>>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

type PauseHook = (String, mpsc::Sender<()>, mpsc::Receiver<()>);

thread_local! {
    static NEXT_PAUSE: RefCell<Option<PauseHook>> = const { RefCell::new(None) };
}

impl PausingCard {
    fn fixture(watch: &str) -> (Fixture, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        NEXT_PAUSE.with(|slot| *slot.borrow_mut() = Some((watch.into(), entered_tx, release_rx)));
        let fixture = Fixture::over(&quiet(), HostSystem::default(), None, Self::wrap);
        (fixture, entered_rx, release_tx)
    }

    fn wrap(fs: HostFs) -> Arc<dyn Fs> {
        let (watch, entered, release) = NEXT_PAUSE.with(|slot| slot.borrow_mut().take()).unwrap();
        Arc::new(PausingCard { fs, watch, entered: Mutex::new(Some(entered)), release: Mutex::new(Some(release)) })
    }

    fn pause(&self, path: &str) {
        if path != self.watch {
            return;
        }
        if let Some(entered) = self.entered.lock().unwrap().take() {
            entered.send(()).ok();
        }
        if let Some(release) = self.release.lock().unwrap().take() {
            release.recv().ok();
        }
    }
}

impl Fs for PausingCard {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.fs.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.fs.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.fs.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.pause(path);
        self.fs.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.fs.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.pause(path);
        self.fs.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.fs.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.fs.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.pause(to);
        self.fs.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        if self.watch == NO_SPACE { Err(io::ErrorKind::PermissionDenied.into()) } else { self.fs.space() }
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_ranged_put_never_takes_over_a_dav_copy_of_a_folder() {
    let (fixture, entered, release) = PausingCard::fixture("/dst");
    fs::create_dir(fixture.root.join("src")).unwrap();
    fs::write(fixture.root.join("src/keep.txt"), b"kept").unwrap();
    let mut client = fixture.connect();
    let copy = thread::spawn(move || client.request("COPY", "/src", &[("Destination", "/dst")], b"").status);
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let unblock = thread::spawn(move || {
        thread::sleep(Duration::from_millis(250));
        release.send(()).ok();
    });
    let put = ranged(&fixture, "/dst", b"bad", 0, 3);
    assert_eq!(put.status, 409, "ranged PUT: {}", put.text());
    unblock.join().unwrap();
    assert_eq!(copy.join().unwrap(), 201);
    assert_eq!(fs::read(fixture.root.join("dst/keep.txt")).unwrap(), b"kept");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_part_request_never_takes_over_a_dav_copy() {
    let (fixture, entered, release) = PausingCard::fixture("/dst");
    fs::create_dir(fixture.root.join("src")).unwrap();
    fs::write(fixture.root.join("src/keep.txt"), b"kept").unwrap();
    let mut client = fixture.connect();
    let copy = thread::spawn(move || client.request("COPY", "/src", &[("Destination", "/dst")], b"").status);
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let unblock = thread::spawn(move || {
        thread::sleep(Duration::from_millis(250));
        release.send(()).ok();
    });
    for method in ["GET", "POST"] {
        let asked = fixture.call(method, "/:api/part?path=/dst", &[], b"");
        assert_eq!(asked.status, 409, "{method} part: {}", asked.text());
    }
    let del = fixture.call("DELETE", "/:api/part?path=/dst", &[], b"");
    assert_eq!(del.status, 409, "DELETE part: {}", del.text());
    unblock.join().unwrap();
    assert_eq!(copy.join().unwrap(), 201);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_ranged_put_with_if_match_never_takes_over_a_dav_copy() {
    let (fixture, entered, release) = PausingCard::fixture("/.target.txt.kgb-copy");
    fs::write(fixture.root.join("target.txt"), b"v1").unwrap();
    fs::write(fixture.root.join("v2.txt"), b"v2-newer").unwrap();
    let tag = fixture.call("HEAD", "/target.txt", &[], b"").headers["etag"].clone();
    let mut client = fixture.connect();
    let copy = thread::spawn(move || client.request("COPY", "/v2.txt", &[("Destination", "/target.txt")], b"").status);
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let unblock = thread::spawn(move || {
        thread::sleep(Duration::from_millis(250));
        release.send(()).ok();
    });
    let headers = [("Content-Range", "bytes 0-2/3"), ("If-Match", tag.as_str())];
    let put = fixture.call("PUT", "/target.txt", &headers, b"bad");
    assert_eq!(put.status, 409, "ranged PUT If-Match: {}", put.text());
    unblock.join().unwrap();
    assert_eq!(copy.join().unwrap(), 204);
    assert_eq!(fs::read(fixture.root.join("target.txt")).unwrap(), b"v2-newer");
    let stale = fixture.call("PUT", "/target.txt", &[("If-Match", tag.as_str())], b"late");
    assert_eq!(stale.status, 412);
}

#[test]
fn a_copy_does_not_begin_while_the_room_is_unknown() {
    let (fixture, ..) = PausingCard::fixture(NO_SPACE);
    fs::write(fixture.root.join("a.txt"), b"alpha").unwrap();
    let copy = fixture.call("COPY", "/a.txt", &[("Destination", "/b.txt")], b"");
    assert!(copy.status >= 400 && !fixture.root.join("b.txt").exists(), "{} {}", copy.status, copy.text());
}

#[test]
fn nothing_uploads_into_a_folder_while_it_is_deleted() {
    let (fixture, entered, release) = PausingCard::fixture("/3ds/kgb/undo/1/0");
    fs::create_dir(fixture.root.join("held")).unwrap();
    let mut client = fixture.connect();
    client.send(b"DELETE /held HTTP/1.1\r\nHost: x\r\n\r\n");
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let put = fixture.call("PUT", "/held/new.bin", &[], b"new");
    release.send(()).unwrap();
    assert_eq!(put.status, 409, "{}", put.text());
    assert_eq!(client.response(false).status, 204);
}

#[test]
fn webdav_move_and_delete_record_paths_on_finished_jobs() {
    use server::state::{Finished, Kind};

    let fixture = Fixture::new();
    assert_eq!(fixture.call("MKCOL", "/music", &[], b"").status, 201);
    assert_eq!(fixture.call("MKCOL", "/music/AlbumA", &[], b"").status, 201);
    assert_eq!(fixture.call("PUT", "/music/AlbumA/01.wav", &[], b"wav").status, 201);
    assert_eq!(fixture.call("PUT", "/music/solo.wav", &[], b"solo").status, 201);

    // WebDAV COPY leaves moved empty.
    assert_eq!(fixture.call("COPY", "/music/solo.wav", &[("Destination", "/music/copy.wav")], b"").status, 201);
    let Some(Finished::Job(copied)) = fixture.state.finished().pop() else { panic!("copied job") };
    assert_eq!(copied.job.kind, Kind::Copy);
    assert!(copied.moved.is_empty());

    // WebDAV file MOVE records source and target paths.
    assert_eq!(fixture.call("MOVE", "/music/solo.wav", &[("Destination", "/music/moved.wav")], b"").status, 201);
    let Some(Finished::Job(moved_file)) = fixture.state.finished().pop() else { panic!("moved file") };
    assert_eq!(moved_file.moved, [("/music/solo.wav".into(), "/music/moved.wav".into())]);

    // WebDAV folder MOVE records folder source and target paths.
    assert_eq!(fixture.call("MOVE", "/music/AlbumA", &[("Destination", "/music/AlbumB")], b"").status, 201);
    let Some(Finished::Job(moved_dir)) = fixture.state.finished().pop() else { panic!("moved folder") };
    assert_eq!(moved_dir.moved, [("/music/AlbumA".into(), "/music/AlbumB".into())]);

    // WebDAV DELETE records deleted path and folder flag explicitly.
    assert_eq!(fixture.call("DELETE", "/music/moved.wav", &[], b"").status, 204);
    let Some(Finished::Job(deleted)) = fixture.state.finished().pop() else { panic!("deleted job") };
    assert_eq!(deleted.job.kind, Kind::Delete);
    assert_eq!(deleted.deleted, [("/music/moved.wav".into(), false)]);

    assert_eq!(fixture.call("DELETE", "/music/AlbumB", &[], b"").status, 204);
    let Some(Finished::Job(deleted_dir)) = fixture.state.finished().pop() else { panic!("deleted dir job") };
    assert_eq!(deleted_dir.job.kind, Kind::Delete);
    assert_eq!(deleted_dir.deleted, [("/music/AlbumB".into(), true)]);
}
