//! Resumable upload tokens, isolation, restarts and takeovers.

use std::sync::Arc;

use server::card;
use server::config::{Settings, UndoSpace};
use server::host::HostSystem;
use server::paths;
use server::platform::Fs;
use server::state::State;

use crate::fixture::{Fixture, Response, cia, ranged, wait_until};

fn console() -> Fixture {
    let settings = Settings { undo_space: UndoSpace::OFF, is_pin_enabled: false, ..Settings::default() };
    Fixture::over(&settings, HostSystem::default(), None, |fs| Arc::new(fs.with_card_names()))
}

fn ranged_with(fixture: &Fixture, path: &str, all: &[u8], start: usize, end: usize, token: &str) -> Response {
    let range = format!("bytes {start}-{}/{}", end - 1, all.len());
    fixture.call("PUT", path, &[("Content-Range", &range), ("X-KGB-Upload", token)], &all[start..end])
}

fn read(fixture: &Fixture, path: &str) -> Vec<u8> {
    card::read_capped(fixture.storages.as_ref(), path, 1 << 20).unwrap()
}

fn exists(fixture: &Fixture, path: &str) -> bool {
    card::metadata(fixture.storages.as_ref(), path).unwrap().is_some()
}

fn plant(fixture: &Fixture, path: &str, bytes: &[u8]) {
    let mut file = fixture.storages.create(path, Some(bytes.len() as u64)).unwrap();
    file.write(bytes).unwrap();
    file.finish().unwrap();
}

#[test]
fn upload_token_isolates_two_senders_on_one_file() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let path = "/d/doc.bin";
    let (first, second) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbb");
    let part_url = format!("/:api/part?path={path}");

    let started = ranged_with(&fixture, path, first, 0, 4, "tab-one");
    assert_eq!(started.status, 202);
    assert_eq!(started.headers.get("x-kgb-upload").map(String::as_str), Some("tab-one"));

    // Another token and a headerless client cannot touch the part.
    assert_eq!(ranged_with(&fixture, path, second, 0, 4, "tab-two").status, 409);
    assert_eq!(ranged_with(&fixture, path, second, 4, 12, "tab-two").status, 409);
    assert_eq!(ranged(&fixture, path, second, 0, 4).status, 409);
    assert_eq!(ranged(&fixture, path, second, 4, 12).status, 409);
    assert_eq!(fixture.call("GET", &part_url, &[("X-KGB-Upload", "tab-two")], b"").status, 409);
    assert_eq!(fixture.call("GET", &part_url, &[], b"").status, 409);
    assert_eq!(fixture.call("DELETE", &part_url, &[("X-KGB-Upload", "tab-two")], b"").status, 409);

    // Matching token probes cleanly, refuses wrong total, then finishes.
    let probe = fixture.call("GET", &part_url, &[("X-KGB-Upload", "tab-one")], b"");
    assert_eq!((probe.status, probe.text()), (200, "{\"received\":4}"));
    assert_eq!(probe.headers.get("x-kgb-upload").map(String::as_str), Some("tab-one"));
    let bad_total =
        fixture.call("PUT", path, &[("Content-Range", "bytes 4-19/20"), ("X-KGB-Upload", "tab-one")], &[b'z'; 16]);
    assert_eq!(bad_total.status, 416);
    assert_eq!(ranged_with(&fixture, path, first, 4, 12, "tab-one").status, 201);
    assert_eq!(read(&fixture, path), first);
}

#[test]
fn sender_restarts_an_abandoned_upload_by_token_delete_or_cancel() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let (old_data, fresh) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbb");

    // Matching client token restarts from byte 0.
    let path = "/d/same-token.bin";
    assert_eq!(ranged_with(&fixture, path, old_data, 0, 4, "job-a").status, 202);
    assert_eq!(ranged_with(&fixture, path, fresh, 0, 12, "job-a").status, 201);
    assert_eq!(read(&fixture, path), fresh);

    // Matching server-issued token also restarts from byte 0.
    let path = "/d/issued.bin";
    let first = ranged(&fixture, path, old_data, 0, 4);
    assert_eq!(first.status, 202);
    let issued = first.headers["x-kgb-upload"].clone();
    assert!(!issued.is_empty());
    assert_eq!(ranged(&fixture, path, fresh, 0, 12).status, 409);
    assert_eq!(ranged_with(&fixture, path, fresh, 0, 12, &issued).status, 201);
    assert_eq!(read(&fixture, path), fresh);

    // Matching-token DELETE on the exact path discards an abandoned upload.
    let path = "/d/drop.bin";
    assert_eq!(ranged_with(&fixture, path, old_data, 0, 4, "abandoned").status, 202);
    assert_eq!(fixture.call("DELETE", "/:api/part?path=/d/DROP.BIN", &[], b"").status, 409);
    assert_eq!(fixture.call("DELETE", "/:api/part?path=/d/drop.bin", &[], b"").status, 409);
    assert_eq!(
        fixture.call("DELETE", "/:api/part?path=/d/drop.bin", &[("X-KGB-Upload", "abandoned")], b"").status,
        204
    );
    assert_eq!(ranged_with(&fixture, path, fresh, 0, 12, "fresh").status, 201);
    assert_eq!(read(&fixture, path), fresh);

    // Cancelling the held job clears both lease and part file.
    let path = "/d/cancel.bin";
    assert_eq!(ranged_with(&fixture, path, old_data, 0, 4, "held-job").status, 202);
    let id = fixture.state.transfers().into_iter().find(|transfer| transfer.job().path() == Some(path)).unwrap().id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
    assert!(!exists(&fixture, "/d/.cancel.bin.kgb-part"));
    assert_eq!(ranged_with(&fixture, path, fresh, 0, 12, "after-cancel").status, 201);
    assert_eq!(read(&fixture, path), fresh);
}

#[test]
fn live_upload_is_taken_over_only_by_its_own_token() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let path = "/d/live.bin";
    let body = vec![b'a'; 4000];
    let other = vec![b'b'; 4000];
    let mut stalled = fixture.connect();
    stalled.send(
        b"PUT /d/live.bin HTTP/1.1\r\nHost: x\r\nX-KGB-Upload: live-a\r\n\
          Content-Range: bytes 0-3999/4000\r\nContent-Length: 4000\r\n\r\n",
    );
    stalled.send(&body[..1000]);
    wait_until(|| fixture.state.received_bytes() >= 1000);

    // Other token and headerless requests cannot interrupt the live stream.
    let part_url = "/:api/part?path=/d/live.bin";
    assert_eq!(ranged_with(&fixture, path, &other, 0, 4000, "live-b").status, 409);
    assert_eq!(fixture.call("GET", part_url, &[("X-KGB-Upload", "live-b")], b"").status, 409);
    assert_eq!(fixture.call("POST", part_url, &[("X-KGB-Upload", "live-b")], b"").status, 409);
    assert_eq!(fixture.call("DELETE", part_url, &[("X-KGB-Upload", "live-b")], b"").status, 409);
    assert_eq!(fixture.call("GET", part_url, &[], b"").status, 409);
    assert_eq!(fixture.call("DELETE", part_url, &[], b"").status, 409);

    // Same token takes over the stalled stream and finishes cleanly.
    let probe = fixture.call("POST", part_url, &[("X-KGB-Upload", "live-a")], b"");
    assert_eq!((probe.status, probe.text()), (200, "{\"received\":1000}"));
    drop(stalled);
    assert_eq!(ranged_with(&fixture, path, &body, 1000, 4000, "live-a").status, 201);
    assert_eq!(read(&fixture, path), body);
}

#[test]
fn leftover_part_is_ignored_by_tokenized_clients_and_bad_tokens_fail() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let part = "/d/.crash.bin.kgb-part";
    plant(&fixture, part, &vec![0u8; 1000]);
    let part_url = "/:api/part?path=/d/crash.bin&size=2000";

    // A tokenized client never resumes or deletes a leftover part.
    let probe = fixture.call("GET", part_url, &[("X-KGB-Upload", "fresh-tok")], b"");
    assert_eq!((probe.status, probe.text()), (200, "{\"received\":0}"));
    assert_eq!(ranged_with(&fixture, "/d/crash.bin", &vec![b'x'; 2000], 1000, 2000, "fresh-tok").status, 416);
    assert_eq!(
        fixture.call("DELETE", "/:api/part?path=/d/crash.bin", &[("X-KGB-Upload", "fresh-tok")], b"").status,
        204
    );
    assert!(exists(&fixture, part));
    assert_eq!(ranged_with(&fixture, "/d/crash.bin", &vec![b'x'; 2000], 0, 2000, "fresh-tok").status, 201);

    // Malformed X-KGB-Upload values answer 400 invalid_header.
    let too_long = "a".repeat(65);
    for bad in ["", "has space", "bad/slash", too_long.as_str()] {
        assert_eq!(fixture.call("PUT", "/d/bad.bin", &[("X-KGB-Upload", bad)], b"x").status, 400, "{bad:?}");
        assert_eq!(fixture.call("GET", "/:api/part?path=/d/bad.bin", &[("X-KGB-Upload", bad)], b"").status, 400);
        assert_eq!(fixture.call("DELETE", "/:api/part?path=/d/bad.bin", &[("X-KGB-Upload", bad)], b"").status, 400);
    }
}

#[test]
fn install_ranged_uploads_keep_senders_and_spellings_apart() {
    let fixture = console();
    let first = cia(0x0004_0000_000A_1000, 100_000);
    let second = cia(0x0004_0000_000B_2000, 100_000);

    // Direct parked package install.
    let started = ranged_with(&fixture, "/:api/install/Game.cia", &first, 0, 50_000, "inst-1");
    assert_eq!(started.status, 202);
    assert_eq!(started.headers.get("x-kgb-upload").map(String::as_str), Some("inst-1"));
    assert_eq!(ranged_with(&fixture, "/:api/install/GAME.CIA", &second, 0, 50_000, "inst-1").status, 409);
    assert_eq!(ranged_with(&fixture, "/:api/install/Game.cia", &second, 0, 50_000, "inst-2").status, 409);
    assert_eq!(ranged_with(&fixture, "/:api/install/Game.cia", &second, 50_000, second.len(), "inst-2").status, 409);
    assert_eq!(ranged(&fixture, "/:api/install/Game.cia", &second, 50_000, second.len()).status, 409);
    assert_eq!(ranged_with(&fixture, "/:api/install/Game.cia", &first, 50_000, first.len(), "inst-1").status, 201);
    assert!(*fixture.system.installed.lock().unwrap() == first);

    // Spooled package install behind a parked one.
    let hold = cia(0x0004_0000_000C_3000, 100_000);
    assert_eq!(ranged_with(&fixture, "/:api/install/hold.cia", &hold, 0, 50_000, "hold-1").status, 202);
    assert_eq!(ranged_with(&fixture, "/:api/install/Pack.cia", &first, 0, 30_000, "pack-1").status, 202);
    assert_eq!(ranged_with(&fixture, "/:api/install/PACK.CIA", &second, 0, 30_000, "pack-2").status, 409);
    assert_eq!(ranged_with(&fixture, "/:api/install/Pack.cia", &second, 0, 30_000, "pack-2").status, 409);
    assert_eq!(ranged_with(&fixture, "/:api/install/Pack.cia", &second, 30_000, second.len(), "pack-2").status, 409);
    let queued = ranged_with(&fixture, "/:api/install/Pack.cia", &first, 30_000, first.len(), "pack-1");
    assert!(queued.status == 202 && queued.text().contains("\"queued\":true"), "{}", queued.text());
    assert_eq!(ranged_with(&fixture, "/:api/install/hold.cia", &hold, 50_000, hold.len(), "hold-1").status, 201);
    wait_until(|| !fixture.state.is_installing());
    assert!(*fixture.system.installed.lock().unwrap() == first);

    // Placed homebrew upload (unlisted) also holds its path.
    let (tool_a, tool_b) = (b"AAAAaaaaaa", b"BBBBbbbbbb");
    assert_eq!(ranged(&fixture, "/:api/install/tool.3dsx", tool_a, 0, 4).status, 202);
    assert_eq!(ranged(&fixture, "/:api/install/TOOL.3DSX", tool_b, 0, 4).status, 409);
    assert_eq!(ranged(&fixture, &paths::href("/3ds/tool.3dsx", false).to_string(), tool_b, 0, 4).status, 409);
    assert_eq!(ranged(&fixture, "/:api/install/tool.3dsx", tool_a, 4, 10).status, 201);
    assert_eq!(read(&fixture, "/3ds/tool.3dsx"), tool_a);
}

#[test]
fn dav_methods_refuse_held_and_active_part_files() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let (first, second) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbb");

    // Direct PUT, COPY and MOVE onto a paused part fail.
    assert_eq!(fixture.call("PUT", "/d/evil.bin", &[], &second[..4]).status, 201);
    assert_eq!(ranged_with(&fixture, "/d/mix.bin", first, 0, 4, "tok-a").status, 202);
    assert_eq!(fixture.call("PUT", "/d/.mix.bin.kgb-part", &[], &second[..4]).status, 409);
    assert_eq!(fixture.call("COPY", "/d/evil.bin", &[("Destination", "/d/.mix.bin.kgb-part")], b"").status, 409);
    assert_eq!(fixture.call("MOVE", "/d/evil.bin", &[("Destination", "/d/.mix.bin.kgb-part")], b"").status, 409);
    assert_eq!(fixture.call("COPY", "/d/.mix.bin.kgb-part", &[("Destination", "/d/leak.bin")], b"").status, 409);
    assert_eq!(fixture.call("DELETE", "/d/.mix.bin.kgb-part", &[], b"").status, 409);
    assert_eq!(fixture.call("DELETE", "/d", &[], b"").status, 409);
    assert_eq!(fixture.call("MOVE", "/d", &[("Destination", "/d2")], b"").status, 409);
    assert_eq!(fixture.call("COPY", "/d", &[("Destination", "/d2")], b"").status, 409);
    assert_eq!(ranged_with(&fixture, "/d/mix.bin", first, 4, 12, "tok-a").status, 201);
    assert_eq!(read(&fixture, "/d/mix.bin"), first);

    // Bounded 255-unit part files refuse direct DAV writes too.
    let long = format!("/d/L{}", "x".repeat(254));
    let long_href = paths::href(&long, false).to_string();
    let bounded_part = card::Wrap::Upload.around(&long);
    assert_eq!(ranged_with(&fixture, &long_href, first, 0, 4, "tok-long").status, 202);
    assert_eq!(fixture.call("PUT", &bounded_part, &[], &second[..4]).status, 409);
    assert_eq!(fixture.call("DELETE", &bounded_part, &[], b"").status, 409);
    assert_eq!(ranged_with(&fixture, &long_href, first, 4, 12, "tok-long").status, 201);
    assert_eq!(read(&fixture, &long), first);

    // Active streaming upload parts also refuse DELETE and PUT.
    fixture.storages.mkdir("/live").unwrap();
    let body = vec![b'a'; 4000];
    let mut stalled = fixture.connect();
    stalled.send(
        b"PUT /live/act.bin HTTP/1.1\r\nHost: x\r\nX-KGB-Upload: tok-live\r\n\
          Content-Range: bytes 0-3999/4000\r\nContent-Length: 4000\r\n\r\n",
    );
    let before = fixture.state.received_bytes();
    stalled.send(&body[..1000]);
    wait_until(|| fixture.state.received_bytes() >= before + 1000);
    assert_eq!(fixture.call("DELETE", "/live/.act.bin.kgb-part", &[], b"").status, 409);
    assert_eq!(fixture.call("PUT", "/live/.act.bin.kgb-part", &[], b"evil").status, 409);
    assert_eq!(fixture.call("MOVE", "/live", &[("Destination", "/live2")], b"").status, 409);
    drop(stalled);
}

#[test]
fn small_size_probe_and_unleased_parts_keep_uploads_safe() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let (first, second) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbb");

    // A smaller size probe never deletes a held part.
    assert_eq!(ranged(&fixture, "/d/shrink.bin", first, 0, 4).status, 202);
    assert_eq!(fixture.call("GET", "/:api/part?path=/d/shrink.bin&size=2", &[], b"").status, 416);
    assert!(exists(&fixture, "/d/.shrink.bin.kgb-part"));
    assert!(fixture.state.holds("/d/shrink.bin"));
    assert_eq!(ranged(&fixture, "/d/shrink.bin", first, 4, 12).status, 201);
    assert_eq!(read(&fixture, "/d/shrink.bin"), first);

    // Unleased pre-restart parts require a fresh start.
    plant(&fixture, "/d/.reboot.bin.kgb-part", b"AAAA");
    let probe_bare = fixture.call("GET", "/:api/part?path=/d/REBOOT.BIN&size=12", &[], b"");
    assert_eq!((probe_bare.status, probe_bare.text()), (200, "{\"received\":0}"));
    assert_eq!(ranged(&fixture, "/d/REBOOT.BIN", second, 4, 12).status, 416);
    assert_eq!(ranged(&fixture, "/d/REBOOT.BIN", second, 0, 12).status, 201);
    assert_eq!(read(&fixture, "/d/REBOOT.BIN"), second);
}

#[test]
fn tokenized_delete_console_cancel_restart_total_and_duplicate_headers() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let (small, big) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbbbbbbbbbb");

    // Headerless DELETE cannot wipe a tokenized upload or parked install.
    assert_eq!(ranged_with(&fixture, "/d/tok.bin", small, 0, 4, "tok-del").status, 202);
    assert_eq!(fixture.call("DELETE", "/:api/part?path=/d/tok.bin", &[], b"").status, 409);
    assert_eq!(fixture.call("DELETE", "/:api/part?path=/d/tok.bin", &[("X-KGB-Upload", "tok-del")], b"").status, 204);

    let package = cia(0x0004_0000_000A_9000, 100_000);
    assert_eq!(ranged_with(&fixture, "/:api/install/Tok.cia", &package, 0, 50_000, "inst-tok").status, 202);
    assert_eq!(fixture.call("DELETE", "/:api/install/Tok.cia", &[], b"").status, 409);
    assert_eq!(fixture.call("POST", "/:api/cancel", &[], b"").status, 200);
    assert_eq!(ranged_with(&fixture, "/:api/install/Tok.cia", &package, 0, package.len(), "inst-2").status, 201);

    // After a console cancel, the app reaps the part file.
    assert_eq!(ranged_with(&fixture, "/d/console.bin", small, 0, 4, "tok-c").status, 202);
    let id = fixture
        .state
        .transfers()
        .into_iter()
        .find(|transfer| transfer.job().path() == Some("/d/console.bin"))
        .unwrap()
        .id();
    assert!(fixture.state.cancel(id));
    fixture.state.reap_abandoned(fixture.storages.as_ref());
    assert!(!exists(&fixture, "/d/.console.bin.kgb-part"));

    // Cancel all also clears unlisted held homebrew parts.
    assert_eq!(ranged_with(&fixture, "/:api/install/unlisted.3dsx", small, 0, 4, "u1").status, 202);
    assert_eq!(fixture.call("POST", "/:api/cancel?every=1", &[], b"").status, 200);
    assert!(!exists(&fixture, "/3ds/.unlisted.3dsx.kgb-part"));
    assert_eq!(ranged_with(&fixture, "/:api/install/unlisted.3dsx", small, 0, 12, "u2").status, 201);

    // Same-token restart updates the listed transfer's total size.
    assert_eq!(ranged_with(&fixture, "/d/resize.bin", small, 0, 4, "tok-r").status, 202);
    assert_eq!(ranged_with(&fixture, "/d/resize.bin", big, 0, 6, "tok-r").status, 202);
    let transfer =
        fixture.state.transfers().into_iter().find(|transfer| transfer.job().path() == Some("/d/resize.bin")).unwrap();
    assert_eq!(transfer.total(), 20);
    assert_eq!(fixture.call("DELETE", "/:api/part?path=/d/resize.bin", &[("X-KGB-Upload", "tok-r")], b"").status, 204);

    // Missing spool file clears held row and lease.
    let hold = cia(0x0004_0000_000A_9001, 100_000);
    assert_eq!(ranged_with(&fixture, "/:api/install/hold-v.cia", &hold, 0, 50_000, "hv").status, 202);
    assert_eq!(ranged_with(&fixture, "/:api/install/vanish.cia", &package, 0, 30_000, "van-1").status, 202);
    let mut spools = Vec::new();
    fixture
        .storages
        .list("/3ds/kgb/queue", &mut |entry| {
            spools.push(entry.name);
            true
        })
        .unwrap();
    for name in spools {
        if name.contains("vanish.cia") {
            fixture.storages.remove_file(&paths::join("/3ds/kgb/queue", &name)).unwrap();
        }
    }
    let gone = fixture.call("POST", "/:api/install/vanish.cia", &[("X-KGB-Upload", "van-1")], b"");
    assert_eq!((gone.status, gone.text()), (200, "{\"received\":0}"));
    assert!(
        !fixture
            .state
            .transfers()
            .iter()
            .any(|transfer| transfer.job().subject == server::state::Subject::Name("vanish.cia".into()))
    );
    assert_eq!(ranged_with(&fixture, "/:api/install/vanish.cia", &package, 0, 30_000, "van-2").status, 202);
    assert_eq!(fixture.call("POST", "/:api/cancel?every=1", &[], b"").status, 200);

    // Duplicate X-KGB-Upload headers are refused with 400 invalid_header.
    let dup = fixture.call(
        "PUT",
        "/d/dup.bin",
        &[("Content-Range", "bytes 0-3/12"), ("X-KGB-Upload", "valid-1"), ("X-KGB-Upload", "bad/second!")],
        &small[..4],
    );
    assert_eq!(dup.status, 400);
    let dup_valid =
        fixture.call("GET", "/:api/part?path=/d/dup.bin", &[("X-KGB-Upload", "tok-1"), ("X-KGB-Upload", "tok-2")], b"");
    assert_eq!(dup_valid.status, 400);
}

#[test]
fn a_part_is_listed_on_the_card_from_its_first_byte_until_it_goes() {
    const LIST: &str = "/3ds/kgb/parts-v1";
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let all = b"AAAAaaaaaaaa";
    let delete = |path: &str| {
        let url = format!("/:api/part?path={path}");
        assert_eq!(fixture.call("DELETE", &url, &[("X-KGB-Upload", "tok")], b"").status, 204);
    };

    // Between two ranges a power cut would leave the part.
    assert_eq!(ranged_with(&fixture, "/d/placed.bin", all, 0, 4, "tok").status, 202);
    assert_eq!(read(&fixture, LIST), b"part /d/placed.bin\n");
    assert_eq!(ranged_with(&fixture, "/d/placed.bin", all, 4, 12, "tok").status, 201);
    assert!(!exists(&fixture, LIST));

    assert_eq!(ranged_with(&fixture, "/d/dropped.bin", all, 0, 4, "tok").status, 202);
    assert_eq!(read(&fixture, LIST), b"part /d/dropped.bin\n");
    delete("/d/dropped.bin");
    assert!(!exists(&fixture, LIST) && !exists(&fixture, "/d/.dropped.bin.kgb-part"));

    // An upload that fails in one request leaves nothing either.
    let mut cut = fixture.connect();
    cut.send(b"PUT /d/cut.bin HTTP/1.1\r\nHost: x\r\nContent-Length: 4000\r\n\r\n");
    let before = fixture.state.received_bytes();
    cut.send(&[b'a'; 1000]);
    wait_until(|| fixture.state.received_bytes() >= before + 1000);
    assert_eq!(read(&fixture, LIST), b"part /d/cut.bin\n");
    drop(cut);
    wait_until(|| !exists(&fixture, LIST));
    assert!(!exists(&fixture, "/d/.cut.bin.kgb-part") && !exists(&fixture, "/d/cut.bin"));

    assert_eq!(fixture.call("PUT", LIST, &[], b"/d/mine.bin\n").status, 403);
}

#[test]
fn a_later_run_removes_the_part_that_a_cut_left() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    assert_eq!(ranged_with(&fixture, "/d/big.bin", b"AAAAaaaaaaaa", 0, 4, "tok").status, 202);
    assert!(exists(&fixture, "/d/.big.bin.kgb-part"));

    // The power went: only the card is left.
    State::new(Settings::default()).sweep_parts(fixture.storages.as_ref());

    assert!(!exists(&fixture, "/d/.big.bin.kgb-part") && !exists(&fixture, "/3ds/kgb/parts-v1"));
}

#[test]
fn a_persons_own_part_files_outlive_uploads_probes_and_deletes() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let all = b"AAAAaaaaaaaa";
    let own = ["/d/.film.mkv.part", "/d/film.mkv.part", "/d/.film.mkv.kgb-part"];
    own.iter().for_each(|path| plant(&fixture, path, b"a download"));
    let url = "/:api/part?path=/d/film.mkv";
    let are_whole = |paths: &[&str]| paths.iter().all(|path| read(&fixture, path) == b"a download");

    // No upload is held: nothing of these names is one.
    assert_eq!(fixture.call("GET", &format!("{url}&size=0"), &[], b"").status, 200);
    assert_eq!(fixture.call("GET", &format!("{url}&size=10"), &[], b"").status, 200);
    assert_eq!(fixture.call("POST", &format!("{url}&size=0"), &[], b"").status, 200);
    assert_eq!(fixture.call("DELETE", url, &[], b"").status, 204);
    assert!(are_whole(&own));

    // The marked name is the upload's own from its start.
    assert_eq!(ranged_with(&fixture, "/d/film.mkv", all, 0, 4, "tok").status, 202);
    assert_eq!(fixture.call("DELETE", url, &[("X-KGB-Upload", "tok")], b"").status, 204);
    assert!(!exists(&fixture, own[2]) && are_whole(&own[..2]));
    assert_eq!(fixture.call("PUT", "/d/film.mkv", &[], all).status, 201);
    assert_eq!(fixture.call("PUT", "/d/film.mkv", &[], b"newer").status, 204);
    assert!(are_whole(&own[..2]) && read(&fixture, "/d/film.mkv") == b"newer");
}

#[test]
fn a_held_part_answers_to_its_own_upload_alone() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let all = b"heldrest";
    let part = "/d/.x.bin.kgb-part";
    assert_eq!(ranged_with(&fixture, "/d/x.bin", all, 0, 4, "tok").status, 202);
    plant(&fixture, "/d/other.bin", b"other");
    let away = [("Destination", "/d/gone.bin")];
    for name in [part, "/d/.X.BIN.KGB-PART", "/d/.x.bin.kgb-part."] {
        let onto = [("Destination", name)];
        let asks =
            [("DELETE", name, &[][..]), ("PUT", name, &[]), ("MOVE", name, &away), ("MOVE", "/d/other.bin", &onto)];
        for (method, path, headers) in asks {
            let sent = fixture.call(method, path, headers, b"");
            assert!(sent.status >= 400 && read(&fixture, part) == b"held", "{method} {path} {name}: {}", sent.status);
        }
    }
    fixture.call("DELETE", "/:api/part?path=/d/other.bin", &[], b"");
    assert_eq!(ranged_with(&fixture, "/d/x.bin", all, 4, 8, "tok").status, 201);
    assert_eq!(read(&fixture, "/d/x.bin"), all);
}
