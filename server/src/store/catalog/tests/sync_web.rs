//! Tests for `WebFetcher`, corrupt cache recovery and input guards.

use std::collections::HashMap;
use std::fmt::Write;
use std::io::{self, Cursor};
use std::net::Ipv4Addr;
use std::sync::Mutex;

use ed25519_compact::{KeyPair, Seed};
use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};
use sha2::{Digest, Sha256};

use super::super::super::extras::ExtrasError;
use super::super::super::extras::shard::{SHARD_COUNT, ShardCache};
use super::super::cache_fs::StoreCacheFs;
use super::super::sync::{StoreFetcher, StoreSources, StoreSync, SyncError, WebFetcher};
use super::super::{StorePlatform, resolve_desc_shard};
use super::mock::MockFs;
use crate::bytes::hex;
use crate::homebrew::fetch::FetchError;
use crate::net::waits::Watch;
use crate::platform::{Answer, Internet, Rest, STATUS_OK, Said, Trust};

const SAMPLE_COMMIT: &str = "657f94d9c57ffab3fd653d11ac0364120f9ddb35";

enum StubReply {
    Moved(String),
    Body { status: u16, bytes: Vec<u8>, length: Option<u64> },
}

struct StubInternet {
    replies: HashMap<String, Result<StubReply, FetchError>>,
    calls: Mutex<Vec<String>>,
}

impl Internet for StubInternet {
    fn link(
        &self,
        url: &str,
        _trust: Trust,
        _rest: Option<&Rest>,
        _watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        self.calls.lock().unwrap().push(url.into());
        match self.replies.get(url) {
            Some(Ok(StubReply::Moved(loc))) => take(Answer::Moved(loc.clone())),
            Some(Ok(StubReply::Body { status, bytes, length })) => {
                let mut cursor = Cursor::new(bytes.as_slice());
                let said = Said { status: *status, ..Said::default() };
                take(Answer::Body { length: *length, body: &mut cursor, said })
            }
            Some(Err(err)) => Err(io::Error::other(err.clone())),
            None => Err(io::Error::other(FetchError::Status(404, None))),
        }
    }
}

struct MapFetcher {
    replies: HashMap<String, Vec<u8>>,
    calls: Mutex<Vec<String>>,
}

impl StoreFetcher for MapFetcher {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError> {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        self.calls.lock().unwrap().push(url.into());
        let Some(bytes) = self.replies.get(url) else {
            return Err(SyncError::HttpStatus(404));
        };
        if bytes.len() > max_bytes {
            return Err(SyncError::TooLarge);
        }
        Ok(bytes.clone())
    }
}

fn pack_gzip(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 2, 0xFF];
    out.extend(compress_to_vec(raw, 6));
    out.extend(crc32fast::hash(raw).to_le_bytes());
    out.extend((raw.len() as u32).to_le_bytes());
    out
}

fn sha_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)).to_ascii_lowercase()
}

#[test]
fn web_fetcher_enforces_https_redirects_size_cap_and_error_keys() {
    const { assert!(size_of::<SyncError>() <= 64) };
    let all = [
        SyncError::InvalidInput,
        SyncError::UnsafeUrl,
        SyncError::NotPublished,
        SyncError::Rollback,
        SyncError::Cancelled,
        SyncError::TooLarge,
        SyncError::HttpStatus(404),
        SyncError::Network(Box::new(FetchError::NoNetwork)),
        SyncError::Extras(ExtrasError::HashMismatch),
        SyncError::Io(io::ErrorKind::NotFound.into()),
    ];
    for err in all {
        let key = err.to_string();
        assert!(!key.is_empty() && key.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_'), "{key:?}");
    }

    let mut replies = HashMap::new();
    replies.insert("https://example.org/start".into(), Ok(StubReply::Moved("https://example.org/final".into())));
    replies.insert(
        "https://example.org/final".into(),
        Ok(StubReply::Body { status: STATUS_OK, bytes: b"hello".to_vec(), length: Some(5) }),
    );
    replies.insert("https://example.org/evil-hop".into(), Ok(StubReply::Moved("http://example.org/plain".into())));
    replies.insert("https://example.org/local-hop".into(), Ok(StubReply::Moved("https://192.168.1.20/p".into())));
    replies.insert(
        "https://example.org/big-len".into(),
        Ok(StubReply::Body { status: STATUS_OK, bytes: vec![b'a'; 64], length: Some(64) }),
    );
    replies.insert(
        "https://example.org/big-stream".into(),
        Ok(StubReply::Body { status: STATUS_OK, bytes: vec![b'a'; 64], length: None }),
    );
    replies.insert(
        "https://example.org/err503".into(),
        Ok(StubReply::Body { status: 503, bytes: Vec::new(), length: Some(0) }),
    );

    let net = StubInternet { replies, calls: Mutex::new(Vec::new()) };
    let web = WebFetcher::new(&net, Some(Ipv4Addr::new(192, 168, 1, 20)));
    let never = || false;

    // Unsafe initial URL never calls Internet::link.
    assert!(matches!(web.fetch_capped("http://example.org/a", 32, &never), Err(SyncError::UnsafeUrl)));
    assert!(matches!(web.fetch_capped("https://192.168.1.20/a", 32, &never), Err(SyncError::UnsafeUrl)));
    assert!(net.calls.lock().unwrap().is_empty());

    // Safe redirect resolves and reads body.
    assert_eq!(web.fetch_capped("https://example.org/start", 32, &never).unwrap(), b"hello");

    // Insecure or private redirect target fails before following.
    assert!(matches!(web.fetch_capped("https://example.org/evil-hop", 32, &never), Err(SyncError::UnsafeUrl)));
    assert!(matches!(web.fetch_capped("https://example.org/local-hop", 32, &never), Err(SyncError::UnsafeUrl)));

    // Stated length or streaming body over max_bytes fails cleanly.
    assert!(matches!(web.fetch_capped("https://example.org/big-len", 16, &never), Err(SyncError::TooLarge)));
    assert!(matches!(web.fetch_capped("https://example.org/big-stream", 16, &never), Err(SyncError::TooLarge)));

    // Non-200 status surfaces HttpStatus and stop() cancels cleanly.
    assert!(matches!(web.fetch_capped("https://example.org/err503", 16, &never), Err(SyncError::HttpStatus(503))));
    assert!(matches!(web.fetch_capped("https://example.org/missing", 16, &never), Err(SyncError::HttpStatus(404))));
    let stopped = || true;
    assert!(matches!(web.fetch_capped("https://example.org/final", 32, &stopped), Err(SyncError::Cancelled)));
}

#[test]
fn corrupt_cached_gz_recovers_desc_target_works_and_bad_sources_fail_before_io() {
    let fs = MockFs::new();
    let pair = KeyPair::from_seed(Seed::new([0x55; Seed::BYTES]));
    let pk = *pair.pk;
    let base = "https://example.org/extras";
    let never = || false;

    // Unsafe base URL fails before calling fetcher.
    let bad_sync = StoreSync::new(
        StoreSources {
            extras_base_url: "http://example.org/extras".into(),
            retro_base_url: base.into(),
            extras_pubkey: Some(pk),
            retro_pubkey: pk,
        },
        StoreCacheFs::new("/3ds/kgb/store").unwrap(),
    );
    let empty_fetcher = MapFetcher { replies: HashMap::new(), calls: Mutex::new(Vec::new()) };
    assert!(matches!(bad_sync.refresh_index(&fs, &empty_fetcher, &never), Err(SyncError::UnsafeUrl)));
    assert!(empty_fetcher.calls.lock().unwrap().is_empty());

    // Build signed index with ranks and 3DS product-code shard.
    let ranks_tsv = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n\
                     88dab27f\t3\t85\t100\t12\t120\t110\t0\n";
    let ranks_gz = pack_gzip(ranks_tsv.as_bytes());
    let target = resolve_desc_shard(StorePlatform::ThreeDs, "0004000000010200", Some("CTR-P-ABCE"), None).unwrap();
    let raw_shard = "kgb-desc\t1\t3ds\nI\t0004000000010200\t0\t\t\t\nT\t0\t3dsdb\ten\tMoss Cavern tale.\n";
    let packed_shard = compress_to_vec_zlib(raw_shard.as_bytes(), 6);

    let empty_raw = "kgb-desc\t1\t3ds\n";
    let empty_z = compress_to_vec_zlib(empty_raw.as_bytes(), 6);
    let mut manifest = String::from("shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256\n");
    for idx in 0..SHARD_COUNT {
        if idx == usize::from(target.bucket) {
            writeln!(
                manifest,
                "{idx:02x}\t{}\t{}\t1\t1\t{}",
                raw_shard.len(),
                packed_shard.len(),
                sha_hex(&packed_shard)
            )
            .unwrap();
        } else {
            writeln!(manifest, "{idx:02x}\t{}\t{}\t0\t0\t{}", empty_raw.len(), empty_z.len(), sha_hex(&empty_z))
                .unwrap();
        }
    }
    let idx_text = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000500\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         desc\t3ds\t{}\t{}\t{}\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots=0\n\
         ranks\tgba\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/gba.ranks.tsv.gz\n",
        sha_hex(manifest.as_bytes()),
        raw_shard.len(),
        packed_shard.len(),
        sha_hex(ranks_tsv.as_bytes()),
        ranks_tsv.len(),
        ranks_gz.len(),
        sha_hex(&ranks_gz),
    );
    let idx_sig = pair.sk.sign(idx_text.as_bytes(), None);

    let mut replies = HashMap::new();
    replies.insert(format!("{base}/store.index.tsv"), idx_text.as_bytes().to_vec());
    replies.insert(format!("{base}/store.index.tsv.sig"), idx_sig.as_ref().to_vec());
    replies.insert(format!("{base}/ranks/gba.ranks.tsv.gz"), ranks_gz);
    replies.insert(format!("{base}/desc/3ds/manifest.tsv"), manifest.into_bytes());
    replies.insert(format!("{base}/desc/3ds/{}", target.filename), packed_shard);
    replies.insert("https://example.org/bad-custom.tsv".into(), b"bad-header\n".to_vec());

    let fetcher = MapFetcher { replies, calls: Mutex::new(Vec::new()) };
    let sync = StoreSync::new(
        StoreSources {
            extras_base_url: base.into(),
            retro_base_url: base.into(),
            extras_pubkey: Some(pk),
            retro_pubkey: pk,
        },
        StoreCacheFs::new("/3ds/kgb/store").unwrap(),
    );
    let index = sync.refresh_index(&fs, &fetcher, &never).unwrap();

    // Corrupt cached ranks `.tsv.gz` is replaced cleanly from network.
    fs.seed_file(&sync.cache().ranks_path("gba").unwrap(), b"corrupt-gz");
    let ranks = sync.ensure_ranks(&fs, &fetcher, &index, "gba", &never).unwrap();
    assert_eq!(ranks.lookup("88dab27f").unwrap().pop_rank, Some(3));

    // Product-code target fetches and resolves description entry.
    let mut ram = ShardCache::new();
    let entry = sync.ensure_desc_target(&fs, &fetcher, &mut ram, &index, &target, &never).unwrap().unwrap();
    assert_eq!(entry.description.unwrap().text, "Moss Cavern tale.");

    // Traversal in platform key fails before touching Fs or Fetcher.
    fs.reset_counts();
    fetcher.calls.lock().unwrap().clear();
    assert!(matches!(sync.ensure_ranks(&fs, &fetcher, &index, "../gba", &never), Err(SyncError::InvalidInput)));
    assert!(matches!(sync.ensure_shots(&fs, &fetcher, &index, "../3ds", &never), Err(SyncError::InvalidInput)));
    assert!(matches!(
        sync.ensure_desc_shard(&fs, &fetcher, &mut ram, &index, "../3ds", "ABC", &never),
        Err(SyncError::InvalidInput)
    ));
    assert_eq!(fs.read_count(), 0);
    assert!(fetcher.calls.lock().unwrap().is_empty());

    // Malformed custom feed fails and writes nothing to SD.
    let custom_err =
        sync.fetch_custom_collection(&fs, &fetcher, "bad-feed", "https://example.org/bad-custom.tsv", &never);
    assert!(matches!(custom_err, Err(SyncError::Extras(ExtrasError::BadHeader))));
    assert!(!fs.exists(&sync.cache().custom_collection_path("bad-feed").unwrap()));
}
