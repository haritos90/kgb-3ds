//! Regression tests for index atomicity, retro rollback, caps and redirects.

use std::collections::HashMap;
use std::fmt::Write;
use std::io::{self, Cursor};
use std::net::Ipv4Addr;
use std::sync::Mutex;

use ed25519_compact::{KeyPair, Seed};
use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};
use sha2::{Digest, Sha256};

use super::super::super::extras::ExtrasError;
use super::super::super::extras::collections::MAX_CUSTOM_RAW_BYTES;
use super::super::super::extras::shard::{SHARD_COUNT, ShardCache, shard_bucket};
use super::super::cache_fs::StoreCacheFs;
use super::super::sync::{StoreFetcher, StoreSources, StoreSync, SyncError, WebFetcher};
use super::mock::MockFs;
use crate::bytes::hex;
use crate::homebrew::fetch::FetchError;
use crate::net::waits::Watch;
use crate::platform::{Answer, Internet, Rest, STATUS_OK, Said, Trust};

const EXTRAS_BASE: &str = "https://example.org/extras";
const RETRO_BASE: &str = "https://example.org/retro";
const SAMPLE_COMMIT: &str = "657f94d9c57ffab3fd653d11ac0364120f9ddb35";

struct MapFetcher {
    replies: HashMap<String, Vec<u8>>,
    calls: Mutex<Vec<String>>,
}

impl MapFetcher {
    fn new() -> MapFetcher {
        MapFetcher { replies: HashMap::new(), calls: Mutex::new(Vec::new()) }
    }

    fn set(&mut self, url: impl Into<String>, body: Vec<u8>) {
        self.replies.insert(url.into(), body);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn clear_calls(&self) {
        self.calls.lock().unwrap().clear();
    }
}

impl StoreFetcher for MapFetcher {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError> {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        self.calls.lock().unwrap().push(url.into());
        let Some(body) = self.replies.get(url) else {
            return Err(SyncError::HttpStatus(404));
        };
        if body.len() > max_bytes {
            return Err(SyncError::TooLarge);
        }
        Ok(body.clone())
    }
}

fn pack_gzip(raw: &[u8], level: u8) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 2, 0xFF];
    out.extend(compress_to_vec(raw, level));
    out.extend(crc32fast::hash(raw).to_le_bytes());
    out.extend((raw.len() as u32).to_le_bytes());
    out
}

fn sha_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)).to_ascii_lowercase()
}

fn build_manifest(bucket: u8, raw: &str, packed: &[u8]) -> Vec<u8> {
    let empty_raw = "kgb-desc\t1\t3ds\n";
    let empty_z = compress_to_vec_zlib(empty_raw.as_bytes(), 6);
    let mut out = String::from("shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256\n");
    for idx in 0..SHARD_COUNT {
        if idx == usize::from(bucket) {
            writeln!(out, "{idx:02x}\t{}\t{}\t1\t1\t{}", raw.len(), packed.len(), sha_hex(packed)).unwrap();
        } else {
            writeln!(out, "{idx:02x}\t{}\t{}\t0\t0\t{}", empty_raw.len(), empty_z.len(), sha_hex(&empty_z)).unwrap();
        }
    }
    out.into_bytes()
}

#[test]
fn failed_index_upgrade_keeps_atomic_bundle_and_refreshes_ram_shards() {
    let fs = MockFs::new();
    let extras = KeyPair::from_seed(Seed::new([0x71; Seed::BYTES]));
    let retro = KeyPair::from_seed(Seed::new([0x72; Seed::BYTES]));
    let sync = StoreSync::new(
        StoreSources {
            extras_base_url: EXTRAS_BASE.into(),
            retro_base_url: RETRO_BASE.into(),
            extras_pubkey: Some(*extras.pk),
            retro_pubkey: *retro.pk,
        },
        StoreCacheFs::new("/3ds/kgb/store").unwrap(),
    );
    let mut fetcher = MapFetcher::new();
    let never = || false;

    let key = "0004000000010000";
    let bucket = shard_bucket(key);
    let raw_v1 = format!("kgb-desc\t1\t3ds\nI\t{key}\t0\t\t\t\nT\t0\t3dsdb\ten\tVersion ONE.\n");
    let raw_v2 = format!("kgb-desc\t1\t3ds\nI\t{key}\t0\t\t\t\nT\t0\t3dsdb\ten\tVersion TWO.\n");
    let z_v1 = compress_to_vec_zlib(raw_v1.as_bytes(), 6);
    let z_v2 = compress_to_vec_zlib(raw_v2.as_bytes(), 6);
    let man_v1 = build_manifest(bucket, &raw_v1, &z_v1);
    let man_v2 = build_manifest(bucket, &raw_v2, &z_v2);

    let make_idx = |ts: u64, man: &[u8]| {
        format!(
            "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
             meta\tschema_version\t1\t0\t0\t0\t\n\
             meta\tsigned_at\t{ts}\t0\t0\t0\t\n\
             meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
             desc\t3ds\t{}\t100\t100\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots=0\n",
            sha_hex(man)
        )
    };

    let idx_v2 = make_idx(1_700_000_200, &man_v1);
    let sig_v2 = extras.sk.sign(idx_v2.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), idx_v2.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v2.as_ref().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/desc/3ds/manifest.tsv"), man_v1);
    fetcher.set(format!("{EXTRAS_BASE}/desc/3ds/{bucket:02x}.z"), z_v1);

    let index_v2 = sync.refresh_index(&fs, &fetcher, &never).unwrap();
    let mut ram = ShardCache::new();
    let e1 = sync.ensure_desc_shard(&fs, &fetcher, &mut ram, &index_v2, "3ds", key, &never).unwrap().unwrap();
    assert_eq!(e1.description.unwrap().text, "Version ONE.");

    // Failed write during v2 -> v3 upgrade keeps v2 intact.
    let idx_v3 = make_idx(1_700_000_300, &man_v2);
    let sig_v3 = extras.sk.sign(idx_v3.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), idx_v3.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v3.as_ref().to_vec());
    fs.fail_writes_ending(Some("store.index.signed.kgb-part"), false);
    assert!(sync.refresh_index(&fs, &fetcher, &never).is_err());
    fs.fail_writes_ending(None, false);
    assert_eq!(sync.load_cached_index(&fs).unwrap().unwrap().signed_at, 1_700_000_200);

    // Older v1 fails rollback; v3 refreshes RAM shard.
    let idx_v1 = make_idx(1_700_000_100, &man_v2);
    let sig_v1 = extras.sk.sign(idx_v1.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), idx_v1.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v1.as_ref().to_vec());
    assert!(matches!(sync.refresh_index(&fs, &fetcher, &never), Err(SyncError::Rollback)));

    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), idx_v3.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig_v3.as_ref().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/desc/3ds/manifest.tsv"), man_v2);
    fetcher.set(format!("{EXTRAS_BASE}/desc/3ds/{bucket:02x}.z"), z_v2);
    let index_v3 = sync.refresh_index(&fs, &fetcher, &never).unwrap();
    let e2 = sync.ensure_desc_shard(&fs, &fetcher, &mut ram, &index_v3, "3ds", key, &never).unwrap().unwrap();
    assert_eq!(e2.description.unwrap().text, "Version TWO.");
}

#[test]
fn retro_index_uses_distinct_pubkey_and_blocks_rollback() {
    let fs = MockFs::new();
    let extras = KeyPair::from_seed(Seed::new([0x73; Seed::BYTES]));
    let retro = KeyPair::from_seed(Seed::new([0x74; Seed::BYTES]));
    let sync = StoreSync::new(
        StoreSources {
            extras_base_url: EXTRAS_BASE.into(),
            retro_base_url: RETRO_BASE.into(),
            extras_pubkey: Some(*extras.pk),
            retro_pubkey: *retro.pk,
        },
        StoreCacheFs::new("/3ds/kgb/store").unwrap(),
    );
    let mut fetcher = MapFetcher::new();
    let never = || false;

    let body_v1 = format!("table\trows\tsha256\tbytes\tpacked\ngba\t1\t{}\t10\t10\n", sha_hex(b"a"));
    let body_v2 = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba\t1\t{}\t10\t10\nsnes\t2\t{}\t20\t20\n",
        sha_hex(b"a"),
        sha_hex(b"b")
    );
    // Wrong signing key (extras key) is refused for retro index.
    let wrong_sig = extras.sk.sign(body_v2.as_bytes(), None);
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv"), body_v2.as_bytes().to_vec());
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), wrong_sig.as_ref().to_vec());
    assert!(matches!(
        sync.refresh_retro_index(&fs, &fetcher, None, &never),
        Err(SyncError::Extras(ExtrasError::BadSignature))
    ));

    // Valid retro key caches v2 atomically and reloads offline.
    let good_sig = retro.sk.sign(body_v2.as_bytes(), None);
    let sha_v2: [u8; 32] = Sha256::digest(body_v2.as_bytes()).into();
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), good_sig.as_ref().to_vec());
    assert_eq!(sync.refresh_retro_index(&fs, &fetcher, Some(sha_v2), &never).unwrap().len(), 2);
    assert_eq!(sync.load_cached_retro_index(&fs).unwrap().unwrap().len(), 2);

    // Pinned cache hit returns v2 with zero network requests.
    fetcher.clear_calls();
    assert_eq!(sync.refresh_retro_index(&fs, &fetcher, Some(sha_v2), &never).unwrap().len(), 2);
    assert!(fetcher.calls().is_empty());

    // StoreIndex meta pin extracts retro_index_sha256 and blocks v1 replay.
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000200\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n",
        sha_hex(body_v2.as_bytes())
    );
    let store_sig = extras.sk.sign(store_idx.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_idx.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), store_sig.as_ref().to_vec());
    sync.refresh_index(&fs, &fetcher, &never).unwrap();
    assert_eq!(sync.pinned_retro_index_sha256(&fs).unwrap(), Some(sha_v2));

    // Replaying older signed v1 against v2 pin fails HashMismatch.
    let sig_v1 = retro.sk.sign(body_v1.as_bytes(), None);
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv"), body_v1.as_bytes().to_vec());
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), sig_v1.as_ref().to_vec());
    let fs_fresh = MockFs::new();
    sync.refresh_index(&fs_fresh, &fetcher, &never).unwrap();
    assert!(matches!(
        sync.refresh_retro_index_pinned(&fs_fresh, &fetcher, &never),
        Err(SyncError::Extras(ExtrasError::HashMismatch))
    ));
    assert!(sync.load_cached_retro_index(&fs_fresh).unwrap().is_none());

    // Failed bundle write on upgrade preserves existing cached v2.
    fs.fail_writes_ending(Some("index.signed.kgb-part"), false);
    assert!(sync.refresh_retro_index(&fs, &fetcher, None, &never).is_err());
    fs.fail_writes_ending(None, false);
    assert_eq!(sync.load_cached_retro_index(&fs).unwrap().unwrap().len(), 2);
}

#[test]
fn ensure_gz_enforces_exact_packed_bytes_and_precancelled_skips_sd_io() {
    let fs = MockFs::new();
    let pair = KeyPair::from_seed(Seed::new([0x75; Seed::BYTES]));
    let pk = *pair.pk;
    let sync = StoreSync::new(
        StoreSources {
            extras_base_url: EXTRAS_BASE.into(),
            retro_base_url: RETRO_BASE.into(),
            extras_pubkey: Some(pk),
            retro_pubkey: pk,
        },
        StoreCacheFs::new("/3ds/kgb/store").unwrap(),
    );
    let mut fetcher = MapFetcher::new();
    let never = || false;

    let ranks_tsv = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n\
                     88dab27f\t1\t90\t500\t20\t200\t150\t0\n\
                     88dab280\t2\t88\t400\t18\t180\t140\t0\n\
                     88dab281\t3\t85\t300\t15\t150\t130\t0\n";
    let packed_lo = pack_gzip(ranks_tsv.as_bytes(), 1);
    let packed_hi = pack_gzip(ranks_tsv.as_bytes(), 9);
    assert!(packed_hi.len() < packed_lo.len());

    let idx_text = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000500\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         ranks\tgba\t{}\t{}\t{}\t3\tpath=ranks/gba.ranks.tsv.gz\n",
        sha_hex(ranks_tsv.as_bytes()),
        ranks_tsv.len(),
        packed_lo.len(),
    );
    let idx_sig = pair.sk.sign(idx_text.as_bytes(), None);
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), idx_text.as_bytes().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), idx_sig.as_ref().to_vec());
    let index = sync.refresh_index(&fs, &fetcher, &never).unwrap();

    // Repacked shorter gzip with matching raw_sha256 fails HashMismatch.
    fetcher.set(format!("{EXTRAS_BASE}/ranks/gba.ranks.tsv.gz"), packed_hi);
    let err = sync.ensure_ranks(&fs, &fetcher, &index, "gba", &never).unwrap_err();
    assert!(matches!(err, SyncError::Extras(ExtrasError::HashMismatch)));
    assert!(!fs.exists(&sync.cache().ranks_path("gba").unwrap()));

    // Pre-cancelled ensure_ranks skips SD reads and keeps stale files.
    let ranks_path = sync.cache().ranks_path("gba").unwrap();
    fs.seed_file(&ranks_path, b"stale-cached-bytes");
    fs.reset_counts();
    let stopped = || true;
    assert!(matches!(sync.ensure_ranks(&fs, &fetcher, &index, "gba", &stopped), Err(SyncError::Cancelled)));
    assert_eq!(fs.read_count(), 0);
    assert!(fs.exists(&ranks_path));

    // Oversized cached custom collection is purged and returns Ok(None).
    let custom_path = sync.cache().custom_collection_path("huge-feed").unwrap();
    fs.seed_oversized(&custom_path, (MAX_CUSTOM_RAW_BYTES as u64) + 1024);
    assert!(sync.load_cached_custom_collection(&fs, "huge-feed").unwrap().is_none());
    assert!(!fs.exists(&custom_path));
}

struct RedirectInternet {
    replies: HashMap<String, (Said, Option<String>, Vec<u8>)>,
}

impl Internet for RedirectInternet {
    fn link(
        &self,
        url: &str,
        _trust: Trust,
        _rest: Option<&Rest>,
        _watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        let Some((said, moved, body)) = self.replies.get(url) else {
            return Err(io::Error::other(FetchError::Status(404, None)));
        };
        if let Some(loc) = moved {
            return take(Answer::Moved(loc.clone()));
        }
        let mut cursor = Cursor::new(body.as_slice());
        take(Answer::Body { length: None, body: &mut cursor, said: said.clone() })
    }
}

#[test]
fn web_fetcher_handles_sas_redirects_doubled_headers_and_capped_growth() {
    let start = "https://github.com/example/repo/releases/download/v1/gba.tsv.gz";
    let sas_token = "A".repeat(520);
    let sas_url =
        format!("https://release-assets.githubusercontent.com/dl/gba.tsv.gz?sig=abc%2Fdef%2F123&pad={sas_token}");
    assert!(sas_url.len() > 512 && sas_url.len() < 4096);

    let mut replies = HashMap::new();
    replies.insert(start.into(), (Said { status: 302, ..Said::default() }, Some(sas_url.clone()), Vec::new()));
    replies.insert(sas_url, (Said { status: STATUS_OK, ..Said::default() }, None, vec![b'x'; 5000]));
    replies.insert(
        "https://example.org/doubled".into(),
        (Said { status: STATUS_OK, is_doubled: true, ..Said::default() }, None, b"ok".to_vec()),
    );
    replies.insert(
        "https://example.org/bad-path-hop".into(),
        (Said { status: 302, ..Said::default() }, Some("https://example.org/a/%2e%2e/secret?q=1".into()), Vec::new()),
    );

    let net = RedirectInternet { replies };
    let web = WebFetcher::new(&net, Some(Ipv4Addr::new(192, 168, 1, 20)));
    let never = || false;

    // Long GitHub Releases SAS redirect with %2F in query succeeds.
    let got = web.fetch_capped(start, 6000, &never).unwrap();
    assert_eq!(got.len(), 5000);
    assert!(got.capacity() <= 6000);

    // Conflicting duplicate headers are rejected.
    assert!(web.fetch_capped("https://example.org/doubled", 64, &never).is_err());

    // Encoded traversal in redirect path is still rejected.
    assert!(matches!(web.fetch_capped("https://example.org/bad-path-hop", 64, &never), Err(SyncError::UnsafeUrl)));
}
