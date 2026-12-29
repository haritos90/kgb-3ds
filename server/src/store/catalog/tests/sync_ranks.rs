//! Unit tests for signed retro ranks index and sync helpers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ed25519_compact::{KeyPair, Seed};

use super::super::super::extras::ExtrasError;
use super::super::super::extras::ranks::RanksFormat;
use super::super::sync::{StoreFetcher, SyncError};
use super::loader::{EXTRAS_BASE, RETRO_BASE, SAMPLE_COMMIT, StubFetcher, make_sync, pack_gzip, sha_hex};
use super::mock::MockFs;

struct CancelAfterStore {
    inner: StubFetcher,
    flag: Arc<AtomicBool>,
}

impl StoreFetcher for CancelAfterStore {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError> {
        let res = self.inner.fetch_capped(url, max_bytes, stop);
        if url.ends_with("tables/index.tsv") {
            self.flag.store(true, Ordering::Release);
        }
        res
    }
}

fn sign(pair: &KeyPair, body: &[u8]) -> Vec<u8> {
    pair.sk.sign(body, None).as_ref().to_vec()
}

fn retro_ranks_fixture(retro_pair: &KeyPair) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let raw = "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
               00c906a3\t5491\t\t45\t870\t\t\n\
               0145f3f4\t6679\t120\t60\t450\t1.75\t80\n";
    let gz = pack_gzip(raw.as_bytes());
    let index = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba.ranks\t2\t{}\t{}\t{}\n",
        sha_hex(raw.as_bytes()),
        raw.len(),
        gz.len()
    );
    let sig = sign(retro_pair, index.as_bytes());
    (index.into_bytes(), sig, gz)
}

#[test]
fn retro_ranks_index_verifies_signature_caches_and_rejects_bad_sig() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x81; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x82; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;
    let (idx_bytes, good_sig, _) = retro_ranks_fixture(&retro_pair);

    // Wrong key signature fails without writing SD cache.
    let mut bad_net = StubFetcher::new();
    bad_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), idx_bytes.clone());
    bad_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), sign(&extras_pair, &idx_bytes));
    let err = sync.refresh_retro_ranks_index(&fs, &bad_net, &never).unwrap_err();
    assert!(matches!(err, SyncError::Extras(ExtrasError::BadSignature)));
    assert!(fs.all_files().is_empty());

    // Tampered signature byte also fails cleanly.
    let mut flipped = good_sig.clone();
    flipped[0] ^= 0xFF;
    bad_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), flipped);
    let err = sync.refresh_retro_ranks_index(&fs, &bad_net, &never).unwrap_err();
    assert!(matches!(err, SyncError::Extras(ExtrasError::BadSignature)));
    assert!(sync.load_cached_retro_ranks_index(&fs).unwrap().is_none());

    // Valid signature persists bundle and reloads offline.
    let mut good_net = StubFetcher::new();
    good_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), idx_bytes);
    good_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), good_sig);
    let loaded = sync.refresh_retro_ranks_index(&fs, &good_net, &never).unwrap();
    assert_eq!(loaded.ranks_for("gba").unwrap().table, "gba.ranks");
    assert!(fs.exists(&sync.cache().retro_ranks_index_path()));

    let cached = sync.load_cached_retro_ranks_index(&fs).unwrap().unwrap();
    assert_eq!(cached.len(), 1);
    assert_eq!(cached.ranks_for("gba").unwrap().rows, 2);

    // Corrupt cached bundle is ignored safely.
    fs.seed_file(&sync.cache().retro_ranks_index_path(), b"tampered-bundle-bytes");
    assert!(sync.load_cached_retro_ranks_index(&fs).unwrap().is_none());
}

#[test]
fn ensure_and_load_retro_ranks_verify_sha256_and_hit_sd_cache() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x83; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x84; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;
    let (idx_bytes, idx_sig, ranks_gz) = retro_ranks_fixture(&retro_pair);

    let mut net = StubFetcher::new();
    net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), idx_bytes);
    net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), idx_sig);
    let index = sync.refresh_retro_ranks_index(&fs, &net, &never).unwrap();

    // SHA-256 mismatch rejects payload and skips SD writes.
    let bad_raw = "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
                   00c906a3\t5491\t\t99\t870\t\t\n\
                   0145f3f4\t6679\t120\t60\t450\t1.75\t80\n";
    let bad_gz = pack_gzip(bad_raw.as_bytes());
    net.set(format!("{RETRO_BASE}/tables/gba.ranks.tsv.gz"), bad_gz);
    let bad_err = sync.ensure_retro_ranks(&fs, &net, &index, "gba", &never).unwrap_err();
    assert!(matches!(bad_err, SyncError::Extras(ExtrasError::HashMismatch)));
    assert!(!fs.exists(&sync.cache().retro_ranks_path("gba").unwrap()));

    // Invalid platform key and unpublished key fail before network.
    let zero_net = StubFetcher::new();
    assert!(matches!(sync.ensure_retro_ranks(&fs, &zero_net, &index, "../gba", &never), Err(SyncError::InvalidInput)));
    assert!(matches!(sync.ensure_retro_ranks(&fs, &zero_net, &index, "snes", &never), Err(SyncError::NotPublished)));
    assert!(matches!(sync.load_cached_retro_ranks(&fs, &index, "../gba"), Err(SyncError::InvalidInput)));
    assert!(sync.load_cached_retro_ranks(&fs, &index, "snes").unwrap().is_none());
    assert_eq!(zero_net.call_count(), 0);

    // Valid table downloads once into dedicated retro ranks folder.
    net.set(format!("{RETRO_BASE}/tables/gba.ranks.tsv.gz"), ranks_gz);
    let table = sync.ensure_retro_ranks(&fs, &net, &index, "gba", &never).unwrap();
    assert_eq!(table.format(), RanksFormat::RetroGamesInfo);
    assert_eq!(table.lookup("00c906a3").unwrap().ra_points, 870);
    assert!(fs.exists(&sync.cache().retro_ranks_path("gba").unwrap()));
    assert!(!fs.exists(&sync.cache().ranks_path("gba").unwrap()));

    // Subsequent ensure and offline load make zero network calls.
    let hit = sync.ensure_retro_ranks(&fs, &zero_net, &index, "gba", &never).unwrap();
    assert_eq!(hit.len(), 2);
    assert_eq!(zero_net.call_count(), 0);
    let offline = sync.load_cached_retro_ranks(&fs, &index, "gba").unwrap().unwrap();
    assert_eq!(offline.lookup("0145f3f4").unwrap().ra_players, Some(120));

    // Tampered SD file is purged cleanly on offline load.
    let path = sync.cache().retro_ranks_path("gba").unwrap();
    fs.seed_file(&path, b"corrupt");
    assert!(sync.load_cached_retro_ranks(&fs, &index, "gba").unwrap().is_none());
    assert!(!fs.exists(&path));
}

#[test]
fn refresh_signed_indexes_updates_only_three_indexes_and_honors_stop() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x85; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x86; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;

    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\ngba-1\tCobalt Drift\tUSA\t2004\tHarbor\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba\t1\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len()
    );
    let retro_sig = sign(&retro_pair, retro_idx.as_bytes());
    let (ranks_idx, ranks_sig, ranks_gz) = retro_ranks_fixture(&retro_pair);
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700008000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n",
        sha_hex(retro_idx.as_bytes()),
    );
    let store_sig = sign(&extras_pair, store_idx.as_bytes());

    let mut net = StubFetcher::new();
    net.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_idx.into_bytes());
    net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), store_sig);
    net.set(format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.into_bytes());
    net.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), retro_sig);
    net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), ranks_idx);
    net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), ranks_sig);
    net.set(format!("{RETRO_BASE}/tables/gba.tsv.gz"), gba_gz);
    net.set(format!("{RETRO_BASE}/tables/gba.ranks.tsv.gz"), ranks_gz);

    assert!(sync.refresh_signed_indexes(&fs, &net, &never));
    assert!(sync.load_cached_index(&fs).unwrap().is_some());
    assert!(sync.load_cached_retro_index(&fs).unwrap().is_some());
    assert!(sync.load_cached_retro_ranks_index(&fs).unwrap().is_some());
    assert!(!net.calls().iter().any(|url| url.ends_with(".tsv.gz")), "must not preload tables: {:?}", net.calls());

    // Offline outage returns false even when pinned indexes are cached.
    let empty_net = StubFetcher::new();
    assert!(!sync.refresh_signed_indexes(&fs, &empty_net, &never));

    // Pre-cancelled stop aborts before network calls.
    let stopped = || true;
    let fresh = MockFs::new();
    let probe = StubFetcher::new();
    assert!(!sync.refresh_signed_indexes(&fresh, &probe, &stopped));
    assert_eq!(probe.call_count(), 0);

    // Mid-flight cancel stops after first index but reports partial update.
    let flag = Arc::new(AtomicBool::new(false));
    let cancel_net = CancelAfterStore { inner: net, flag: flag.clone() };
    let mid_stop = || flag.load(Ordering::Acquire);
    assert!(sync.refresh_signed_indexes(&fresh, &cancel_net, &mid_stop));
    assert!(sync.load_cached_index(&fresh).unwrap().is_some());
    assert!(sync.load_cached_retro_index(&fresh).unwrap().is_none());
}
