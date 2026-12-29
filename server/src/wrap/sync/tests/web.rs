use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::failure::Failure;
use crate::homebrew::fetch::FetchError;
use crate::net::waits::Watch;
use crate::platform::{Answer, Internet, Rest, STATUS_OK, Said, Trust};

enum MockReply {
    Moved(String),
    Body { status: u16, length: Option<u64>, encoding: Option<String>, bytes: Vec<u8> },
    BodyThenError { bytes: Vec<u8>, kind: io::ErrorKind },
    Error(io::ErrorKind),
    HttpStatus(u32),
}

struct MockInternet {
    replies: Mutex<VecDeque<MockReply>>,
    seen_urls: Mutex<Vec<String>>,
    interrupted_then_stop: Option<(AtomicBool, AtomicUsize)>,
}

impl MockInternet {
    fn new(replies: Vec<MockReply>) -> MockInternet {
        MockInternet {
            replies: Mutex::new(replies.into()),
            seen_urls: Mutex::new(Vec::new()),
            interrupted_then_stop: None,
        }
    }
}

struct InterruptingReader<'a> {
    stop: &'a AtomicBool,
    reads: &'a AtomicUsize,
}

impl Read for InterruptingReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.reads.fetch_add(1, Ordering::Relaxed);
        if count == 0 {
            buf[0] = b'A';
            return Ok(1);
        }
        self.stop.store(true, Ordering::Relaxed);
        Err(io::Error::from(io::ErrorKind::Interrupted))
    }
}

impl Internet for MockInternet {
    fn link(
        &self,
        url: &str,
        trust: Trust,
        _rest: Option<&Rest>,
        _watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        assert_eq!(trust, Trust::Public);
        self.seen_urls.lock().unwrap().push(url.to_string());
        if let Some((stop, reads)) = &self.interrupted_then_stop {
            let mut reader = InterruptingReader { stop, reads };
            let said = Said { status: STATUS_OK, ..Said::default() };
            return take(Answer::Body { length: None, body: &mut reader, said });
        }
        let reply = self.replies.lock().unwrap().pop_front().unwrap();
        match reply {
            MockReply::Moved(loc) => take(Answer::Moved(loc)),
            MockReply::Body { status, length, encoding, bytes } => {
                let mut cursor = io::Cursor::new(bytes);
                let said = Said { status, encoding, ..Said::default() };
                take(Answer::Body { length, body: &mut cursor, said })
            }
            MockReply::BodyThenError { bytes, kind } => {
                let mut cursor = io::Cursor::new(bytes);
                let said = Said { status: STATUS_OK, ..Said::default() };
                take(Answer::Body { length: None, body: &mut cursor, said })?;
                Err(io::Error::from(kind))
            }
            MockReply::Error(kind) => Err(io::Error::from(kind)),
            MockReply::HttpStatus(code) => Err(io::Error::other(FetchError::Status(code, None))),
        }
    }
}

fn fetcher_for(net: &MockInternet) -> WebCoreFetcher<'_> {
    WebCoreFetcher::with_internet(net, Some(Ipv4Addr::new(192, 168, 1, 30)))
}

#[test]
fn rejects_unsafe_urls_private_ips_credentials_injection_and_traversal() {
    assert!(is_safe_core_url("https://cdn.example/cores/gambatte.kct"));
    assert!(is_safe_core_url("https://objects.githubusercontent.com/releases/v1/core.kct"));

    let private_a = format!("https://{}/cores", dotted([10, 0, 0, 1]));
    let private_b = format!("https://{}/cores", dotted([172, 16, 0, 5]));
    let private_c = format!("https://{}/cores", dotted([192, 168, 2, 10]));
    let overlong = format!("https://cdn.example/{}", "a".repeat(MAX_CORE_URL_BYTES));

    let bad = [
        "http://cdn.example/cores",
        "ftp://cdn.example/cores",
        "https://localhost/cores",
        "https://sub.localhost/cores",
        "https://router/cores",
        "https://nas/cores",
        "https://printer.local/cores",
        "https://printer.home.arpa/cores",
        "https://home.arpa/cores",
        "https://box.internal/cores",
        "https://127.0.0.1/cores",
        "https://192.168.1.20/cores",
        "https://192.0.0.1/cores",
        "https://192.0.2.1/cores",
        "https://198.51.100.1/cores",
        "https://203.0.113.1/cores",
        "https://169.254.1.1/cores",
        "https://100.64.0.1/cores",
        "https://0.0.0.0/cores",
        "https://224.0.0.1/cores",
        "https://[::1]/cores",
        "https://user:pass@cdn.example/cores",
        "https://cdn.example/cores?token=1",
        "https://cdn.example/cores#frag",
        "https://cdn.example/cores/../secret",
        "https://cdn.example/cores/./secret",
        "https://cdn.example/cores/%2e%2e/secret",
        "https://cdn.example/cores/%252e%252e/secret",
        "https://cdn.example/cores/%25%32%65%25%32%65/secret",
        "https://cdn.example/cores/%25%32%66secret",
        "https://cdn.example/cores/%25%35%63secret",
        "https://cdn.example/cores/%25%30%30secret",
        "https://cdn.example/cores/%25%32e/secret",
        "https://cdn.example/cores/%ZZ/secret",
        "https://cdn.example/cores/%2fsecret",
        "https://cdn.example/cores/%5csecret",
        "https://cdn.example/cores\r\nX-Inject: 1",
        "https://cdn.example/cores with space",
        private_a.as_str(),
        private_b.as_str(),
        private_c.as_str(),
        overlong.as_str(),
    ];
    for url in bad {
        assert!(!is_safe_core_url(url), "{url}");
        assert_eq!(CoreSync::new(url, [0u8; 32], CoreCacheFs::default_root()), Err(SyncError::InvalidUrl), "{url}");
    }

    // Trailing slash on base URL is normalized cleanly.
    let normalized = CoreSync::new("https://cdn.example/cores/", [0u8; 32], CoreCacheFs::default_root()).unwrap();
    assert_eq!(normalized.base_url(), "https://cdn.example/cores");
}

#[test]
fn web_fetcher_follows_safe_https_redirects_and_blocks_downgrades_or_private_hops() {
    // GitHub-style presigned HTTPS redirect with query succeeds.
    let cdn_url = "https://objects.githubusercontent.com/asset/gambatte.kct?X-Amz-Expires=300&response-content-type=application%2Foctet-stream";
    let net = MockInternet::new(vec![
        MockReply::Moved(cdn_url.into()),
        MockReply::Body { status: STATUS_OK, length: Some(4), encoding: None, bytes: b"KCT1".to_vec() },
    ]);
    let data = fetcher_for(&net)
        .fetch_small("https://github.com/org/repo/releases/download/v1/gambatte.kct", 16, StopRef::Fn(&never_stop))
        .unwrap();
    assert_eq!(data, b"KCT1");
    assert_eq!(net.seen_urls.lock().unwrap().len(), 2);

    // HTTP downgrade on redirect is blocked immediately.
    let downgrade = MockInternet::new(vec![MockReply::Moved("http://cdn.example/gambatte.kct".into())]);
    assert_eq!(
        fetcher_for(&downgrade).fetch_small("https://cdn.example/gambatte.kct", 16, StopRef::Fn(&never_stop)),
        Err(SyncError::InvalidUrl)
    );
    assert_eq!(downgrade.seen_urls.lock().unwrap().len(), 1);

    // Unsafe redirect targets are blocked before connecting.
    let unsafe_hops = [
        "https://192.168.1.30/evil",
        "https://localhost/evil",
        "https://router/evil",
        "https://printer.home.arpa/evil",
        "https://198.51.100.5/evil",
        "https://user:pass@cdn.example/evil",
        "https://cdn.example/../evil",
        "https://cdn.example/%25%32%65%25%32%65/evil",
        "https://cdn.example/file?sig=%25%30%30",
        "https://cdn.example/file#frag",
    ];
    for hop in unsafe_hops {
        let net = MockInternet::new(vec![MockReply::Moved(hop.into())]);
        assert_eq!(
            fetcher_for(&net).fetch_small("https://cdn.example/start", 16, StopRef::Fn(&never_stop)),
            Err(SyncError::InvalidUrl),
            "{hop}"
        );
        assert_eq!(net.seen_urls.lock().unwrap().len(), 1);
    }

    // More than five redirects fails with TooManyRedirects.
    let loop_net = MockInternet::new((0..7).map(|i| MockReply::Moved(format!("https://cdn.example/hop{i}"))).collect());
    assert_eq!(
        fetcher_for(&loop_net).fetch_small("https://cdn.example/start", 16, StopRef::Fn(&never_stop)),
        Err(SyncError::Network(Failure::TooManyRedirects))
    );
}

#[test]
fn web_fetcher_enforces_exact_max_bytes_on_chunked_and_sized_bodies_and_stop() {
    // Chunked body (no Content-Length) exceeding max_bytes aborts mid-stream.
    let big_body = vec![0xAB; 10_000];
    let chunked_net = MockInternet::new(vec![MockReply::Body {
        status: STATUS_OK,
        length: None,
        encoding: None,
        bytes: big_body.clone(),
    }]);
    let mut sink = Vec::new();
    let err = fetcher_for(&chunked_net)
        .stream_to_writer("https://cdn.example/core.kct", 5_000, &mut sink, StopRef::Fn(&never_stop))
        .unwrap_err();
    assert_eq!(err, SyncError::TooLarge);
    assert!(sink.len() <= 5_000);

    // Exact max_bytes chunked body succeeds.
    let exact_net = MockInternet::new(vec![MockReply::Body {
        status: STATUS_OK,
        length: None,
        encoding: Some("identity".into()),
        bytes: vec![0xCD; 5_000],
    }]);
    let mut exact_sink = Vec::new();
    let written = fetcher_for(&exact_net)
        .stream_to_writer("https://cdn.example/core.kct", 5_000, &mut exact_sink, StopRef::Fn(&never_stop))
        .unwrap();
    assert_eq!(written, 5_000);
    assert_eq!(exact_sink.len(), 5_000);

    // Declared Content-Length over cap fails before writing.
    let declared_net = MockInternet::new(vec![MockReply::Body {
        status: STATUS_OK,
        length: Some(5_001),
        encoding: None,
        bytes: big_body,
    }]);
    let mut zero_sink = Vec::new();
    assert_eq!(
        fetcher_for(&declared_net).stream_to_writer(
            "https://cdn.example/core.kct",
            5_000,
            &mut zero_sink,
            StopRef::Fn(&never_stop),
        ),
        Err(SyncError::TooLarge)
    );
    assert!(zero_sink.is_empty());

    // HTTP status, non-identity encoding, and transport errors fail cleanly.
    let missing_net = MockInternet::new(vec![MockReply::HttpStatus(404)]);
    assert_eq!(
        fetcher_for(&missing_net).fetch_small("https://cdn.example/missing", 64, StopRef::Fn(&never_stop)),
        Err(SyncError::HttpStatus(404))
    );
    let gzip_net = MockInternet::new(vec![MockReply::Body {
        status: STATUS_OK,
        length: Some(4),
        encoding: Some("gzip".into()),
        bytes: b"1234".to_vec(),
    }]);
    assert_eq!(
        fetcher_for(&gzip_net).fetch_small("https://cdn.example/gz", 64, StopRef::Fn(&never_stop)),
        Err(SyncError::Network(Failure::InvalidReply))
    );
    let broken_net = MockInternet::new(vec![MockReply::Error(io::ErrorKind::ConnectionReset)]);
    assert_eq!(
        fetcher_for(&broken_net).fetch_small("https://cdn.example/reset", 64, StopRef::Fn(&never_stop)),
        Err(SyncError::Network(Failure::ConnectionClosed))
    );
    // Transport error after body callback must never be swallowed.
    let trailing_err = MockInternet::new(vec![MockReply::BodyThenError {
        bytes: b"KCT1".to_vec(),
        kind: io::ErrorKind::ConnectionReset,
    }]);
    assert_eq!(
        fetcher_for(&trailing_err).fetch_small("https://cdn.example/trail", 64, StopRef::Fn(&never_stop)),
        Err(SyncError::Network(Failure::ConnectionClosed))
    );
    let over_small = MockInternet::new(vec![MockReply::Body {
        status: STATUS_OK,
        length: None,
        encoding: None,
        bytes: vec![b'x'; 65],
    }]);
    assert_eq!(
        fetcher_for(&over_small).fetch_small("https://cdn.example/big.sig", 64, StopRef::Fn(&never_stop)),
        Err(SyncError::TooLarge)
    );

    // Mid-stream stop exits without spinning even after Interrupted.
    let cancel_net = MockInternet {
        replies: Mutex::new(VecDeque::new()),
        seen_urls: Mutex::new(Vec::new()),
        interrupted_then_stop: Some((AtomicBool::new(false), AtomicUsize::new(0))),
    };
    let stop_fn = || cancel_net.interrupted_then_stop.as_ref().unwrap().0.load(Ordering::Relaxed);
    let mut cancel_sink = Vec::new();
    let err = fetcher_for(&cancel_net)
        .stream_to_writer("https://cdn.example/core.kct", 8_192, &mut cancel_sink, StopRef::Fn(&stop_fn))
        .unwrap_err();
    assert_eq!(err, SyncError::Cancelled);
    assert_eq!(cancel_net.interrupted_then_stop.as_ref().unwrap().1.load(Ordering::Relaxed), 2);
}

#[test]
fn end_to_end_sync_via_web_fetcher_caches_verifies_and_prunes() {
    let (_dir, fs) = temp_fs("web-e2e");
    let state = test_state();
    let sync = test_sync();
    let gb = build_fixture("gambatte", 3, false, 10_000);
    let (tsv, sig, _) = signed_manifest(1_700_001_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);

    // Seed an obsolete KCT file for pruning.
    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    let obsolete = sync.cache().kct_path("obsolete_core").unwrap();
    card::write_whole(&fs, &obsolete, b"old").unwrap();

    let net = MockInternet::new(vec![
        MockReply::Body { status: STATUS_OK, length: Some(tsv.len() as u64), encoding: None, bytes: tsv },
        MockReply::Body { status: STATUS_OK, length: Some(sig.len() as u64), encoding: None, bytes: sig },
        MockReply::Moved("https://objects.githubusercontent.com/dl/gambatte.kct?X-Amz-Sig=abc".into()),
        MockReply::Body { status: STATUS_OK, length: None, encoding: None, bytes: gb.bytes.clone() },
    ]);
    let fetcher = fetcher_for(&net);
    let manifest = sync.refresh_manifest(&fs, &fetcher, &never_stop).unwrap();
    let kct_path =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap();
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), gb.bytes);
    assert_eq!(sync.cache().prune_unknown_kcts(&fs, &manifest).unwrap(), 1);
    assert!(Fs::stat(&fs, &obsolete).is_err());
    assert_eq!(net.seen_urls.lock().unwrap().len(), 4);

    // Second ensure_core_kct hits SD cache with zero network requests.
    let again =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap();
    assert_eq!(again, kct_path);
    assert_eq!(net.seen_urls.lock().unwrap().len(), 4);
}
