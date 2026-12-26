//! The Speed page, its probes, and kept pacing.

use server::config::Settings;
use server::homebrew::fetch::FetchError;
use server::host::HostSystem;
use server::message::Level;
use server::platform::{Io, MEASURED_IO, Pacing, PauseOn, Wait, Worker};
use server::x509::{Refusal, Unsupported, Untrusted};

use crate::fixture::{Fixture, wait_until};

fn debug() -> Settings {
    Settings { is_pin_enabled: false, is_debug: true, ..Settings::default() }
}

/// A debug server whose HTTPS downloads get `web_bytes` zeros.
fn serving(web_bytes: Option<u64>) -> Fixture {
    let mut system = HostSystem::default();
    system.web_bytes = web_bytes;
    let fixture = Fixture::configured(&debug(), system, None);
    std::fs::create_dir_all(fixture.root.join("3ds/kgb")).unwrap();
    fixture
}

#[test]
fn the_page_and_probes_open_only_with_debug() {
    let plain = Fixture::new();
    for (method, path) in
        [("GET", "/:api/debug/speed"), ("POST", "/:api/debug/card?size=1"), ("POST", "/:api/debug/internet")]
    {
        assert_eq!(plain.call(method, path, &[], b"").status, 404, "{path}");
    }
    let fixture = serving(None);
    let page = fixture.call("GET", "/:api/debug/speed", &[], b"");
    assert_eq!((page.status, page.headers["content-type"].as_str()), (200, "text/html; charset=utf-8"));
    assert!(page.text().contains(&format!("<title>{} · Speed</title>", server::NAME)));
    let packed = fixture.call("GET", "/:api/debug/speed", &[("Accept-Encoding", "gzip")], b"");
    assert_eq!(packed.headers["content-encoding"], "gzip");
    assert_ne!(packed.headers["etag"], fixture.call("GET", "/", &[("Accept", "text/html")], b"").headers["etag"]);
}

#[test]
fn the_card_probe_writes_reads_and_removes_its_file() {
    let fixture = serving(None);
    let card = fixture.call("POST", "/:api/debug/card?size=700001", &[], b"");
    assert_eq!(card.status, 200, "{}", card.text());
    assert!(card.text().starts_with("{\"bytes\":700001,\"write_ms\":") && card.text().contains("\"read_ms\":"));
    assert!(!fixture.root.join("3ds/kgb/speed.tmp").exists());
    assert!(fixture.logged().iter().any(|line| line.starts_with("TEST card 683.6K write ")), "{:?}", fixture.logged());
    assert_eq!(fixture.call("POST", "/:api/debug/card?size=x", &[], b"").status, 400);
    assert_eq!(fixture.call("POST", "/:api/debug/card?size=268435457", &[], b"").status, 400);
    assert_eq!(fixture.call("GET", "/:api/debug/card?size=1", &[], b"").status, 405);
}

#[test]
fn the_card_probe_creates_a_missing_app_folder() {
    let fixture = serving(None);
    wait_until(|| fixture.root.join("3ds/kgb/queue").is_dir());
    std::fs::remove_dir_all(fixture.root.join("3ds")).unwrap();
    let card = fixture.call("POST", "/:api/debug/card?size=4096", &[], b"");
    assert_eq!(card.status, 200, "{}", card.text());
    assert!(fixture.root.join("3ds/kgb").is_dir());
}

#[test]
fn the_internet_probe_reads_the_console_download_and_drops_it() {
    let offline = serving(None);
    assert_eq!(offline.call("POST", "/:api/debug/internet", &[], b"").status, 500);
    let fixture = serving(Some(3_000_000));
    let fetched = fixture.call("POST", "/:api/debug/internet", &[], b"");
    assert_eq!(fetched.status, 200, "{}", fetched.text());
    let wanted = "{\"url\":\"https://speed.cloudflare.com/__down?bytes=25000000\",\"bytes\":3000000,\"first_ms\":";
    assert!(fetched.text().starts_with(wanted), "{}", fetched.text());
    let named = fixture.call("POST", "/:api/debug/internet?url=https%3A%2F%2Fexample.org%2Fbig", &[], b"");
    assert!(named.text().starts_with("{\"url\":\"https://example.org/big\",\"bytes\":3000000,"));
    assert!(!named.text().contains("handshake_ms"), "{}", named.text());
    let checked = fixture.call("POST", "/:api/debug/internet?url=https%3A%2F%2Fexample.org%2Fbig&check=on", &[], b"");
    let times = ",\"handshake_ms\":0,\"checked_handshake_ms\":0,\"repeated_handshake_ms\":0}";
    assert!(checked.text().ends_with(times), "{}", checked.text());
    assert!(fixture.logged().iter().any(|line| line.starts_with("TEST internet 2.9M ")), "{:?}", fixture.logged());
    assert!(fixture.system.started.lock().unwrap().contains(&Worker::SpeedTest));
    // The home network is not the console's to probe.
    for url in ["http%3A%2F%2Fexample.org%2Fbig", "https%3A%2F%2F192.168.1.1%2F", "https%3A%2F%2Frouter.local%2F"] {
        let refused = fixture.call("POST", &format!("/:api/debug/internet?url={url}"), &[], b"");
        assert_eq!(refused.status, 400, "{url}: {}", refused.text());
    }
}

#[test]
fn the_internet_probe_answers_the_fetchs_own_cause() {
    let probe = |error: FetchError, query: &str| {
        let mut system = HostSystem::default();
        system.web_bytes = Some(1);
        system.web_error = Some(error);
        let fixture = Fixture::configured(&debug(), system, None);
        fixture.call("POST", &format!("/:api/debug/internet{query}"), &[], b"")
    };
    let refused = probe(FetchError::Refused, "");
    assert_eq!(
        (refused.status, refused.text()),
        (502, r#"{"code":"secure_failed","error":"Secure connection failed","fix":"Try again later"}"#)
    );
    let limited = probe(FetchError::Certificate(Refusal::Unsupported(Unsupported::NameConstraints)), "?check=on");
    assert_eq!(
        (limited.status, limited.text()),
        (
            502,
            r#"{"code":"certificate_unsupported","error":"Certificate not supported","fix":"Report it if it lasts","detail":"NameConstraints"}"#,
        )
    );
    let distrusted = probe(FetchError::Certificate(Refusal::UnknownAuthority(Untrusted::Distrusted)), "?check=on");
    assert_eq!(
        (distrusted.status, distrusted.text()),
        (
            502,
            r#"{"code":"unknown_authority","error":"Unknown certificate authority","fix":"Check the Wi-Fi settings","detail":"Distrusted"}"#,
        )
    );
}

#[test]
fn kept_pacing_waits_for_the_app_to_save_it_and_defaults_bring_it_back() {
    let fixture = serving(None);
    let kept = fixture.call("POST", "/:api/debug/tune?read=16384&read_pause=0&keep=1", &[], b"");
    assert_eq!(kept.status, 200);
    assert!(kept.text().contains("\"kept\":{\"read\":16384,"), "{}", kept.text());
    assert!(
        kept.text().contains("\"defaults\":{\"read\":131072,\"write\":131072,\"read_pause\":16,\"write_pause\":0,")
    );
    assert_eq!((fixture.state.settings().io.read_max, fixture.state.settings().io.read_pause_ms), (16384, 0));
    assert!(fixture.state.take_unsaved() && !fixture.state.take_unsaved());
    assert!(
        fixture.logged().iter().any(|line| line.starts_with("KEEP pacing read=16384 write=")),
        "{:?}",
        fixture.logged()
    );
    let tried = fixture.call("POST", "/:api/debug/tune?write=8192", &[], b"");
    assert!(tried.text().contains("\"write\":8192") && tried.text().contains("\"restarting\":false"));
    assert!(!fixture.state.take_unsaved() && fixture.state.settings().io.write_max != 8192);
    for refused in ["read=0", "write=2097152", "read_pause=101", "socket=4096", "socket=65536", "read=x", "send=4096"] {
        let answer = fixture.call("POST", &format!("/:api/debug/tune?{refused}"), &[], b"");
        assert_eq!(answer.status, 400, "{refused}");
    }
    for refused in
        ["wait=spin", "pause_on=never", "queue=0", "queue=15", "rest=8001", "clock=fast", "socket_service=4096"]
    {
        let answer = fixture.call("POST", &format!("/:api/debug/tune?{refused}"), &[], b"");
        assert_eq!(answer.status, 400, "{refused}");
    }
    assert_eq!(fixture.system.io().write_max, 8192);
    let reset = fixture.call("POST", "/:api/debug/tune?defaults=1", &[], b"");
    assert_eq!(reset.status, 200);
    assert_eq!((fixture.system.io(), fixture.state.settings().io), (MEASURED_IO, MEASURED_IO));
    assert!(fixture.state.take_unsaved());
    let plain = Io { socket: 0, ..MEASURED_IO };
    assert!(fixture.call("POST", "/:api/debug/tune?socket=0", &[], b"").text().contains("\"socket\":0,"));
    assert_eq!(fixture.system.io(), plain);
}

#[test]
fn sizes_that_stand_in_after_a_failure_are_never_kept() {
    let fixture = serving(None);
    let tune = |query: &str| fixture.call("POST", &format!("/:api/debug/tune?{query}"), &[], b"").status;
    let kept = Settings { io: Io { read_max: 0x4000, read_pause_ms: 8, ..MEASURED_IO }, ..fixture.state.settings() };
    fixture.state.set_settings(kept);
    let sized = |socket: u32, from: Io| Io { socket, receive_buffer: 0, send_buffer: 0, ..from };
    let fallback = Io { read_pause_ms: 0, is_fallback: true, ..sized(0, MEASURED_IO) };
    fixture.system.set_io(fallback);
    // The Speed page names what is in force.
    for tried in ["write=8192", "socket=0&read=131072&read_pause=0&write=8192&write_pause=0"] {
        assert_eq!(tune(tried), 200, "trying is free");
        assert_eq!(fixture.system.io(), Io { write_max: 8192, ..fallback }, "{tried}");
    }
    for saved in ["keep=1", "socket=0&keep=1", "receive=0&send=0&keep=1", "socket_service=1048576"] {
        assert_eq!(tune(saved), 409, "{saved}");
        assert_eq!(fixture.state.settings(), kept, "{saved}");
    }
    for (chosen, socket) in [("socket=16384", 16384), ("socket=0&receive=0&send=0", 0)] {
        fixture.system.set_io(fallback);
        assert_eq!(tune(&format!("{chosen}&keep=1")), 200, "{chosen}: sizes chosen by hand");
        assert_eq!(fixture.system.io(), sized(socket, kept.io), "{chosen}");
        assert_eq!(fixture.state.settings().io, sized(socket, kept.io), "{chosen}");
    }
    fixture.system.set_io(fallback);
    assert_eq!((tune("defaults=1"), fixture.system.io()), (200, MEASURED_IO));
}

#[test]
fn a_listener_refused_its_buffers_is_paced_as_a_plain_one() {
    let mut system = HostSystem::default();
    (system.fail_sizes, system.io) = (true.into(), MEASURED_IO.into());
    let fixture = Fixture::configured(&debug(), system, None);
    assert_eq!(fixture.server.buffers(), (0, 0));
    assert_eq!(fixture.system.io(), MEASURED_IO, "the next listener asks for sizes again");
    let body = vec![1; 400_000];
    assert_eq!(fixture.call("PUT", "/:api/debug/null", &[], &body).status, 200);
    let plain = MEASURED_IO.plain();
    let lines = fixture.logged_at_rest();
    let stats: Vec<&String> = lines.iter().filter(|line| line.starts_with("STAT ")).collect();
    assert!(stats.len() == 1 && stats[0].contains(&format!(" {plain} ")), "{lines:?}");
    let told = fixture.call("GET", "/:api/debug/tune", &[], b"");
    let told = told.text();
    assert!(told.contains("\"read_pause\":0,\"write_pause\":0,\"socket\":0,\"receive\":0,\"send\":0,"), "{told}");
    // As with every fallback: free to try, never kept.
    let tune = |query: &str| fixture.call("POST", &format!("/:api/debug/tune?{query}"), &[], b"").status;
    assert_eq!((tune("keep=1"), fixture.state.settings().io), (409, MEASURED_IO));
    let tried = Io { write_max: 8192, ..plain };
    assert_eq!((tune("write=8192"), fixture.system.io()), (200, tried.still_asking(&MEASURED_IO)));
    assert_eq!(fixture.system.io_over(fixture.server.buffers()), tried);
    assert_eq!(fixture.system.io().buffers(), MEASURED_IO.buffers(), "the next listener still asks for its sizes");
    let sizes = "socket=0&receive=0&send=0";
    assert_eq!((tune(sizes), fixture.system.io().buffers()), (200, (0, 0)), "given up by hand");
}

#[test]
fn every_switch_is_set_by_query_and_read_back() {
    let fixture = serving(None);
    fixture.call("POST", "/:api/debug/tune?defaults=1", &[], b"");
    assert!(fixture.state.take_unsaved());
    let query = "wait=block&pause_on=empty&queue=3&rest=500&clock=full&receive=16384&send=49152&read_pause=0";
    let tuned = fixture.call("POST", &format!("/:api/debug/tune?{query}"), &[], b"");
    let words = "\"socket\":32768,\"receive\":16384,\"send\":49152,\"wait\":\"block\",\"pause_on\":\"empty\",\"queue\":3,\"rest\":500,\"clock\":\"full\"";
    assert!(tuned.text().contains(words), "{}", tuned.text());
    let wanted = Io {
        read_pause_ms: 0,
        receive_buffer: 16384,
        send_buffer: 49152,
        wait: Wait::Block,
        pause_on: PauseOn::Empty,
        queue: 3,
        poll_rest_us: 500,
        is_full_speed: true,
        ..MEASURED_IO
    };
    assert_eq!(fixture.system.io(), wanted);
    assert!(!fixture.state.take_unsaved());
    let body: Vec<u8> = (0..900_001).map(|i| (i % 251) as u8).collect();
    assert_eq!(fixture.call("PUT", "/blocking.bin", &[], &body).status, 201);
    assert_eq!(fixture.call("GET", "/blocking.bin", &[], b"").body, body);
    let service = fixture.call("POST", "/:api/debug/tune?socket_service=1048576", &[], b"");
    assert!(service.text().contains("\"socket_service\":1048576"));
    assert_eq!(fixture.state.settings().socket_service_bytes, 0x10_0000);
    assert!(fixture.state.take_unsaved());
}

/// The largest read a statistics line names.
fn read_max(line: &str) -> Option<usize> {
    line.split(" read_max=").nth(1)?.split(' ').next()?.parse().ok()
}

#[test]
fn large_requests_log_their_socket_calls_while_debug_is_on() {
    let fixture = serving(None);
    fixture.call("POST", "/:api/debug/tune?defaults=1", &[], b"");
    let body = vec![1u8; 400_000];
    assert_eq!(fixture.call("PUT", "/:api/debug/null", &[], &body).status, 200);
    assert_eq!(fixture.call("GET", "/:api/debug/zeros?size=300000", &[], b"").body.len(), 300_000);
    fixture.call("GET", "/:api/debug/zeros?size=1000", &[], b"");
    let logged = fixture.logged_at_rest();
    let stats: Vec<&String> = logged.iter().filter(|line| line.starts_with("STAT ")).collect();
    assert_eq!(stats.len(), 2, "{logged:?}");
    assert!(stats[0].starts_with("STAT receive PUT /:api/debug/null bytes=400"), "{}", stats[0]);
    assert!(
        stats[0].contains(" reads=") && read_max(stats[0]).is_some_and(|n| (1..=131_072).contains(&n)),
        "{}",
        stats[0]
    );
    assert!(stats[1].starts_with("STAT send GET /:api/debug/zeros bytes=300"), "{}", stats[1]);
    assert!(stats[1].contains(" read=131072 write=131072 read_pause=16 "), "{}", stats[1]);
    assert!(stats[1].contains(" core=? priority=? mhz=0 wifi_start=3 wifi_end=3 lulls="), "{}", stats[1]);
    assert!(
        stats[1].contains(" lull_max=") && stats[1].contains(" lull_ms=") && stats[1].contains(" worker="),
        "{}",
        stats[1]
    );
    assert!(stats[1].ends_with(" hold=off exclusive=? ndm=? services=???? scan=?"), "{}", stats[1]);
    assert!(logged.iter().any(|line| line.starts_with("TEST upload ")));
    let plain = Fixture::new();
    plain.call("PUT", "/big.bin", &[], &body);
    assert!(!plain.logged().iter().any(|line| line.starts_with("STAT ")));
}

#[test]
fn statistics_follow_the_logs_level_not_the_debug_options() {
    let body = vec![1u8; 400_000];
    let stats = |settings: Settings| {
        let fixture = Fixture::configured(&settings, HostSystem::default(), None);
        fixture.call("PUT", "/big.bin", &[], &body);
        fixture.logged_at_rest().iter().filter(|line| line.starts_with("STAT ")).count()
    };
    let plain = Settings { is_pin_enabled: false, ..Settings::default() };
    assert_eq!(stats(plain), 0);
    assert_eq!(stats(Settings { system_log: Some(Level::Verbose), ..plain }), 1);
    assert_eq!(stats(Settings { system_log: Some(Level::Normal), ..debug() }), 0);
}
