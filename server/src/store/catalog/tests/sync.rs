//! Unit tests for verified on-demand catalog sync coordinator.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ed25519_compact::{KeyPair, Seed};
use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};
use sha2::{Digest, Sha256};

use super::super::super::extras::ExtrasError;
use super::super::super::extras::shard::{SHARD_COUNT, ShardCache, shard_bucket};
use super::super::cache_fs::StoreCacheFs;
use super::super::sync::{StoreFetcher, StoreSources, StoreSync, SyncError, safe_join_url};
use super::mock::MockFs;
use crate::bytes::hex;

const EXTRAS_BASE: &str = "https://example.org/extras";
const RETRO_BASE: &str = "https://example.org/retro";
const SAMPLE_COMMIT: &str = "657f94d9c57ffab3fd653d11ac0364120f9ddb35";

struct MockFetcher {
    responses: HashMap<String, Vec<u8>>,
    calls: Mutex<Vec<String>>,
    flip_stop_after_call: Option<Arc<AtomicBool>>,
}

impl MockFetcher {
    fn new() -> MockFetcher {
        MockFetcher { responses: HashMap::new(), calls: Mutex::new(Vec::new()), flip_stop_after_call: None }
    }

    fn set(&mut self, url: impl Into<String>, body: Vec<u8>) {
        self.responses.insert(url.into(), body);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn clear_calls(&self) {
        self.calls.lock().unwrap().clear();
    }
}

impl StoreFetcher for MockFetcher {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError> {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        self.calls.lock().unwrap().push(url.into());
        if let Some(flag) = &self.flip_stop_after_call {
            flag.store(true, Ordering::SeqCst);
        }
        let Some(body) = self.responses.get(url) else {
            return Err(SyncError::HttpStatus(404));
        };
        if body.len() > max_bytes {
            return Err(SyncError::TooLarge);
        }
        Ok(body.clone())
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

fn test_keys() -> (KeyPair, [u8; 32]) {
    let pair = KeyPair::from_seed(Seed::new([0x42; Seed::BYTES]));
    let pk = *pair.pk;
    (pair, pk)
}

fn build_manifest(platform: &str, bucket: u8, raw: &str, packed: &[u8]) -> Vec<u8> {
    let empty_raw = format!("kgb-desc\t1\t{platform}\n");
    let empty_z = compress_to_vec_zlib(empty_raw.as_bytes(), 6);
    let empty_sha = sha_hex(&empty_z);
    let target_sha = sha_hex(packed);
    let mut out = String::from("shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256\n");
    for idx in 0..SHARD_COUNT {
        if idx == usize::from(bucket) {
            writeln!(out, "{idx:02x}\t{}\t{}\t1\t1\t{target_sha}", raw.len(), packed.len()).unwrap();
        } else {
            writeln!(out, "{idx:02x}\t{}\t{}\t0\t0\t{empty_sha}", empty_raw.len(), empty_z.len()).unwrap();
        }
    }
    out.into_bytes()
}

fn make_sync(extras_pubkey: [u8; 32], retro_pubkey: [u8; 32]) -> StoreSync {
    let sources = StoreSources {
        extras_base_url: EXTRAS_BASE.into(),
        retro_base_url: RETRO_BASE.into(),
        extras_pubkey,
        retro_pubkey,
    };
    StoreSync::new(sources, StoreCacheFs::new("/3ds/kgb/store").unwrap())
}

fn retro_stamp(body: &[u8], signed_at: u64, sk: &ed25519_compact::SecretKey) -> (Vec<u8>, Vec<u8>) {
    let stamp = format!("{}  index.tsv\nsigned\t{signed_at}\n", sha_hex(body));
    let sig = sk.sign(stamp.as_bytes(), None);
    (stamp.into_bytes(), sig.as_ref().to_vec())
}

#[test]
fn refresh_index_verifies_ed25519_and_blocks_rollback() {
    let fs = MockFs::new();
    let (pair, pk) = test_keys();
    let sync = make_sync(pk, pk);
    let mut fetcher = MockFetcher::new();
    let never = || false;

    let index_v2 = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000200\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n"
    );
    let sig_v2 = pair.sk.sign(index_v2.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), index_v2.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v2.as_ref().to_vec());

    // Tampered signature fails and writes nothing to SD.
    let mut bad_sig = *sig_v2;
    bad_sig[0] ^= 0xFF;
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), bad_sig.to_vec());
    let err = sync.refresh_index(&fs, &fetcher, &never).unwrap_err();
    assert!(matches!(err, SyncError::Extras(ExtrasError::BadSignature)));
    assert!(fs.all_files().is_empty());

    // Valid signature caches v2 index and reloads offline.
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v2.as_ref().to_vec());
    let loaded = sync.refresh_index(&fs, &fetcher, &never).unwrap();
    assert_eq!(loaded.signed_at, 1_700_000_200);
    assert_eq!(sync.load_cached_index(&fs).unwrap().unwrap().signed_at, 1_700_000_200);

    // Older signed_at is rejected as Rollback and keeps v2.
    let index_v1 = index_v2.replace("1700000200", "1700000100");
    let sig_v1 = pair.sk.sign(index_v1.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), index_v1.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v1.as_ref().to_vec());
    let rollback = sync.refresh_index(&fs, &fetcher, &never).unwrap_err();
    assert!(matches!(rollback, SyncError::Rollback));
    assert_eq!(sync.load_cached_index(&fs).unwrap().unwrap().signed_at, 1_700_000_200);

    // Same timestamp succeeds idempotently.
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), index_v2.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v2.as_ref().to_vec());
    assert_eq!(sync.refresh_index(&fs, &fetcher, &never).unwrap().signed_at, 1_700_000_200);
}

#[test]
fn verified_artifacts_use_cache_with_zero_network_and_refuse_tampered_sha256() {
    let fs = MockFs::new();
    let (pair, pk) = test_keys();
    let retro_pair = KeyPair::from_seed(Seed::new([0x43; Seed::BYTES]));
    let sync = make_sync(pk, *retro_pair.pk);
    let mut fetcher = MockFetcher::new();
    let never = || false;

    let retro_tsv = "key\tname\tregion\tyear\n88dab27f\tCobalt Drift\tUSA\t2004\n";
    let retro_gz = pack_gzip(retro_tsv.as_bytes());
    let retro_idx_text = format!(
        "table\trows\tsha256\tbytes\tpacked\n\
         gba\t1\t{}\t{}\t{}\n",
        sha_hex(retro_tsv.as_bytes()),
        retro_tsv.len(),
        retro_gz.len()
    );
    let (stamp, stamp_sig) = retro_stamp(retro_idx_text.as_bytes(), 1_700_000_300, &retro_pair.sk);
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv"), retro_idx_text.as_bytes().to_vec());
    fetcher.set(format!("{RETRO_BASE}/tables/index.sha256"), stamp);
    fetcher.set(format!("{RETRO_BASE}/tables/index.sha256.sig"), stamp_sig);

    let ranks_tsv = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n\
                     88dab27f\t1\t90\t500\t20\t200\t150\t0\n";
    let ranks_gz = pack_gzip(ranks_tsv.as_bytes());

    let cols_tsv = "kgb-collections\t1\n\
                    C\tbest-gba\tgba\ttop\tBest GBA\tCurator\thttps://example.org/list\t1\n\
                    M\tbest-gba\t1\t88dab27f\tBright adventure\n";
    let cols_gz = pack_gzip(cols_tsv.as_bytes());

    let shots_tsv = "title\tfolder\tcount\n0004000000010000\tbase\t2\n";
    let shots_gz = pack_gzip(shots_tsv.as_bytes());

    let idx_text = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000300\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         shots\t3ds\t{}\t{}\t{}\t1\tpacked_sha256={};path=shots/3ds.shots.tsv.gz\n\
         collections\tall\t{}\t{}\t{}\t1\tentries=1;packed_sha256={};path=collections.tsv.gz\n\
         ranks\tgba\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/gba.ranks.tsv.gz\n",
        sha_hex(shots_tsv.as_bytes()),
        shots_tsv.len(),
        shots_gz.len(),
        sha_hex(&shots_gz),
        sha_hex(cols_tsv.as_bytes()),
        cols_tsv.len(),
        cols_gz.len(),
        sha_hex(&cols_gz),
        sha_hex(ranks_tsv.as_bytes()),
        ranks_tsv.len(),
        ranks_gz.len(),
        sha_hex(&ranks_gz),
    );
    let idx_sig = pair.sk.sign(idx_text.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), idx_text.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), idx_sig.as_ref().to_vec());

    let retro_idx = sync.refresh_retro_index(&fs, &fetcher, &never).unwrap();
    let store_idx = sync.refresh_index(&fs, &fetcher, &never).unwrap();

    // Tampered retro table fails SHA-256 and skips SD writes.
    let mut bad_retro_gz = retro_gz.clone();
    *bad_retro_gz.last_mut().unwrap() ^= 0x01;
    fetcher.set(format!("{RETRO_BASE}/tables/gba.tsv.gz"), bad_retro_gz);
    let bad_err = sync.ensure_retro_table(&fs, &fetcher, &retro_idx, "gba", &never).unwrap_err();
    assert!(matches!(bad_err, SyncError::Extras(ExtrasError::CorruptCompression | ExtrasError::HashMismatch)));
    assert!(!fs.exists(&sync.cache().retro_table_path("gba").unwrap()));

    // Tampered packed ranks fails SHA-256 and skips SD writes.
    let mut bad_ranks = ranks_gz.clone();
    bad_ranks[0] ^= 0xFF;
    fetcher.set(format!("{EXTRAS_BASE}/ranks/gba.ranks.tsv.gz"), bad_ranks);
    let bad_rank_err = sync.ensure_ranks(&fs, &fetcher, &store_idx, "gba", &never).unwrap_err();
    assert!(matches!(bad_rank_err, SyncError::Extras(ExtrasError::HashMismatch)));
    assert!(!fs.exists(&sync.cache().ranks_path("gba").unwrap()));

    // Valid artifacts cache once, then hit SD without network.
    fetcher.set(format!("{RETRO_BASE}/tables/gba.tsv.gz"), retro_gz);
    fetcher.set(format!("{EXTRAS_BASE}/ranks/gba.ranks.tsv.gz"), ranks_gz);
    fetcher.set(format!("{EXTRAS_BASE}/collections.tsv.gz"), cols_gz);
    fetcher.set(format!("{EXTRAS_BASE}/shots/3ds.shots.tsv.gz"), shots_gz);

    let retro = sync.ensure_retro_table(&fs, &fetcher, &retro_idx, "gba", &never).unwrap();
    assert_eq!(retro.lookup("88dab27f").unwrap().name(), "Cobalt Drift");
    let ranks = sync.ensure_ranks(&fs, &fetcher, &store_idx, "gba", &never).unwrap();
    assert_eq!(ranks.lookup("88dab27f").unwrap().pop_rank, Some(1));
    let cols = sync.ensure_collections(&fs, &fetcher, &store_idx, &never).unwrap();
    assert_eq!(cols.len(), 1);
    let shots = sync.ensure_shots(&fs, &fetcher, &store_idx, "3ds", &never).unwrap();
    assert_eq!(shots.len(), 1);

    fetcher.clear_calls();
    assert_eq!(sync.ensure_retro_table(&fs, &fetcher, &retro_idx, "gba", &never).unwrap().len(), 1);
    assert_eq!(sync.ensure_ranks(&fs, &fetcher, &store_idx, "gba", &never).unwrap().len(), 1);
    assert_eq!(sync.ensure_collections(&fs, &fetcher, &store_idx, &never).unwrap().len(), 1);
    assert_eq!(sync.ensure_shots(&fs, &fetcher, &store_idx, "3ds", &never).unwrap().len(), 1);
    assert!(fetcher.calls().is_empty(), "cache hits must make 0 network requests");
}

#[test]
fn desc_shard_fetches_verifies_recovers_corrupt_sd_and_hits_cache() {
    let fs = MockFs::new();
    let (pair, pk) = test_keys();
    let sync = make_sync(pk, pk);
    let mut fetcher = MockFetcher::new();
    let never = || false;

    let key = "0004000000010000";
    let bucket = shard_bucket(key);
    let raw_shard = format!("kgb-desc\t1\t3ds\nI\t{key}\t0\tbase\t2\t\nT\t0\t3dsdb\ten\tLantern Echo story.\n");
    let packed_shard = compress_to_vec_zlib(raw_shard.as_bytes(), 6);
    let manifest_bytes = build_manifest("3ds", bucket, &raw_shard, &packed_shard);

    let idx_text = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000400\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         desc\t3ds\t{}\t{}\t{}\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots=1\n",
        sha_hex(&manifest_bytes),
        raw_shard.len(),
        packed_shard.len(),
    );
    let idx_sig = pair.sk.sign(idx_text.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), idx_text.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), idx_sig.as_ref().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/desc/3ds/manifest.tsv"), manifest_bytes);
    let shard_url = format!("{EXTRAS_BASE}/desc/3ds/{bucket:02x}.z");

    let index = sync.refresh_index(&fs, &fetcher, &never).unwrap();
    let mut ram = ShardCache::new();

    // Tampered network shard fails SHA-256 and skips SD.
    let mut bad_z = packed_shard.clone();
    bad_z[0] ^= 0xFF;
    fetcher.set(shard_url.clone(), bad_z);
    let err = sync.ensure_desc_shard(&fs, &fetcher, &mut ram, &index, "3ds", key, &never).unwrap_err();
    assert!(matches!(err, SyncError::Extras(ExtrasError::HashMismatch)));
    assert!(!fs.exists(&sync.cache().shard_bucket_path("3ds", bucket).unwrap()));

    // Valid network shard caches and serves hits without network.
    fetcher.set(shard_url.clone(), packed_shard);
    let found = sync.ensure_desc_shard(&fs, &fetcher, &mut ram, &index, "3ds", key, &never).unwrap().unwrap();
    assert_eq!(found.description.unwrap().text, "Lantern Echo story.");

    fetcher.clear_calls();
    let cached = sync.ensure_desc_shard(&fs, &fetcher, &mut ram, &index, "3ds", key, &never).unwrap().unwrap();
    assert_eq!(cached.key, key);
    assert!(fetcher.calls().is_empty());

    // Fresh RAM cache hits verified SD without network.
    let mut fresh_ram = ShardCache::new();
    assert!(sync.ensure_desc_shard(&fs, &fetcher, &mut fresh_ram, &index, "3ds", key, &never).unwrap().is_some());
    assert!(fetcher.calls().is_empty());

    // Corrupt cached `.z` file is deleted and cleanly refetched.
    let sd_path = sync.cache().shard_bucket_path("3ds", bucket).unwrap();
    fs.seed_file(&sd_path, b"corrupt-cached-bytes");
    let mut clean_ram = ShardCache::new();
    let recovered = sync.ensure_desc_shard(&fs, &fetcher, &mut clean_ram, &index, "3ds", key, &never).unwrap().unwrap();
    assert_eq!(recovered.description.unwrap().text, "Lantern Echo story.");
    assert_eq!(fetcher.calls(), vec![shard_url]);
}

#[test]
fn custom_feeds_traversal_unsafe_urls_and_stop_cancellation_are_enforced() {
    let fs = MockFs::new();
    let (_, pk) = test_keys();
    let sync = make_sync(pk, pk);
    let mut fetcher = MockFetcher::new();
    let never = || false;

    // Unsafe URLs and traversal fail before any network call.
    for (base, rel) in [
        ("http://example.org/extras", "store.index.tsv"),
        ("https://127.0.0.1/extras", "store.index.tsv"),
        ("https://192.168.1.20/extras", "store.index.tsv"),
        ("https://example.org/extras?token=1", "store.index.tsv"),
        (EXTRAS_BASE, "../secret.tsv"),
        (EXTRAS_BASE, "/abs.tsv"),
        (EXTRAS_BASE, "https://evil.example/a"),
        (EXTRAS_BASE, "ranks/%2e%2e/x"),
    ] {
        assert!(matches!(safe_join_url(base, rel), Err(SyncError::UnsafeUrl)), "{base} + {rel}");
    }

    fs.reset_counts();
    fetcher.clear_calls();
    assert!(matches!(
        sync.fetch_custom_collection(&fs, &fetcher, "../evil", "https://example.org/feed.tsv", &never),
        Err(SyncError::InvalidInput)
    ));
    assert!(matches!(
        sync.fetch_custom_collection(&fs, &fetcher, "my-feed", "http://example.org/feed.tsv", &never),
        Err(SyncError::UnsafeUrl)
    ));
    assert!(matches!(
        sync.fetch_custom_collection(&fs, &fetcher, "my-feed", "https://192.168.1.20/feed.tsv", &never),
        Err(SyncError::UnsafeUrl)
    ));
    assert_eq!(fs.read_count(), 0);
    assert!(fetcher.calls().is_empty());

    // Valid custom collection feed caches atomically and reloads offline.
    let feed_url = "https://example.org/feeds/rpgs.tsv";
    let feed_tsv = "kgb-collections\t1\n\
                    C\tcozy-rpgs\tgba\ttop\tCozy RPGs\tCurator\thttps://example.org/cozy\t1\n\
                    M\tcozy-rpgs\t1\t88dab27f\tWarm palette\n";
    fetcher.set(feed_url, feed_tsv.as_bytes().to_vec());
    let custom = sync.fetch_custom_collection(&fs, &fetcher, "cozy-rpgs", feed_url, &never).unwrap();
    assert_eq!(custom.len(), 1);
    assert_eq!(sync.load_cached_custom_collection(&fs, "cozy-rpgs").unwrap().unwrap().len(), 1);

    // Pre-cancelled stop() aborts immediately with 0 network calls.
    let stopped = || true;
    fetcher.clear_calls();
    let cancel_err = sync.fetch_custom_collection(&fs, &fetcher, "cancel-pre", feed_url, &stopped).unwrap_err();
    assert!(matches!(cancel_err, SyncError::Cancelled));
    assert!(fetcher.calls().is_empty());
    assert!(!fs.exists(&sync.cache().custom_collection_path("cancel-pre").unwrap()));

    // Mid-flight cancellation aborts before writing and leaves no parts.
    let mid_flag = Arc::new(AtomicBool::new(false));
    fetcher.flip_stop_after_call = Some(Arc::clone(&mid_flag));
    let mid_stop = || mid_flag.load(Ordering::SeqCst);
    let mid_err = sync.fetch_custom_collection(&fs, &fetcher, "cancel-mid", feed_url, &mid_stop).unwrap_err();
    assert!(matches!(mid_err, SyncError::Cancelled));
    assert!(!fs.exists(&sync.cache().custom_collection_path("cancel-mid").unwrap()));
    assert!(fs.all_files().iter().all(|path| !path.contains("part")));
}
