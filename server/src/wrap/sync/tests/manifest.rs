use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::card;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

#[test]
fn refreshes_caches_and_rejects_rollback_and_bad_signatures() {
    let (_dir, fs) = temp_fs("manifest-flow");
    let sync = test_sync();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let row = manifest_row("gambatte", &gb, "gambatte.kct", true);

    let (tsv_v2, sig_v2, _) = signed_manifest(1_700_000_200, std::slice::from_ref(&row));
    let fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_v2.clone()),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_v2.clone()),
    ]);
    let loaded = sync.refresh_manifest(&fs, &fetcher, &never_stop).unwrap();
    assert_eq!(loaded.signed_at, 1_700_000_200);
    assert_eq!(fetcher.call_count(), 2);

    // Reload from SD confirms atomic persistence.
    let cached = sync.cache().load_cached_manifest(&fs, sync.pubkey()).unwrap().unwrap();
    assert_eq!(cached, loaded);

    // Older signed_at is rejected with Rollback without touching cache.
    let (tsv_v1, sig_v1, _) = signed_manifest(1_700_000_100, std::slice::from_ref(&row));
    let rollback_fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_v1),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_v1),
    ]);
    assert_eq!(sync.refresh_manifest(&fs, &rollback_fetcher, &never_stop), Err(SyncError::Rollback));
    assert_eq!(sync.cache().load_cached_manifest(&fs, sync.pubkey()).unwrap().unwrap().signed_at, 1_700_000_200);

    // Equal signed_at succeeds cleanly.
    let same = sync.refresh_manifest(&fs, &fetcher, &never_stop).unwrap();
    assert_eq!(same.signed_at, 1_700_000_200);

    // Bad signature is rejected without touching valid cache.
    let mut bad_sig = sig_v2.clone();
    bad_sig[0] ^= 0x01;
    let bad_sig_fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_v2.clone()),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), bad_sig),
    ]);
    assert_eq!(sync.refresh_manifest(&fs, &bad_sig_fetcher, &never_stop), Err(SyncError::BadSignature));
    assert_eq!(sync.cache().load_cached_manifest(&fs, sync.pubkey()).unwrap().unwrap().signed_at, 1_700_000_200);

    // Tampered manifest with original signature is rejected.
    let mut tampered = tsv_v2.clone();
    tampered[0] = b'X';
    let tamper_fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tampered),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_v2),
    ]);
    assert_eq!(sync.refresh_manifest(&fs, &tamper_fetcher, &never_stop), Err(SyncError::BadSignature));

    // Newer signed_at advances the cached manifest.
    let (tsv_v3, sig_v3, _) = signed_manifest(1_700_000_300, std::slice::from_ref(&row));
    let newer_fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_v3),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_v3),
    ]);
    let updated = sync.refresh_manifest(&fs, &newer_fetcher, &never_stop).unwrap();
    assert_eq!(updated.signed_at, 1_700_000_300);
    assert_eq!(sync.cache().load_cached_manifest(&fs, sync.pubkey()).unwrap().unwrap().signed_at, 1_700_000_300);
}

#[test]
fn refresh_heals_corrupt_cache_and_honors_cancellation() {
    let (_dir, fs) = temp_fs("manifest-heal");
    let sync = test_sync();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let row = manifest_row("gambatte", &gb, "gambatte.kct", true);
    let (tsv, sig, _) = signed_manifest(1_700_000_500, &[row]);

    // Write corrupt cached bundle first.
    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    card::write_whole(&fs, &sync.cache().manifest_bundle_path(), b"corrupt").unwrap();

    // Cancelled refresh stops before any network call.
    let stop = AtomicBool::new(true);
    let check = || stop.load(Ordering::Relaxed);
    let fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv.clone()),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig.clone()),
    ]);
    assert_eq!(sync.refresh_manifest(&fs, &fetcher, &check), Err(SyncError::Cancelled));
    assert_eq!(fetcher.call_count(), 0);

    // Valid signed manifest heals the corrupt cache.
    let loaded = sync.refresh_manifest(&fs, &fetcher, &never_stop).unwrap();
    assert_eq!(loaded.signed_at, 1_700_000_500);
    assert_eq!(sync.cache().load_cached_manifest(&fs, sync.pubkey()).unwrap().unwrap().signed_at, 1_700_000_500);
}

struct CountingFailFs {
    inner: HostFs,
    fail_tsv_create: AtomicBool,
    creates: AtomicUsize,
}

impl Fs for CountingFailFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.creates.fetch_add(1, Ordering::Relaxed);
        if self.fail_tsv_create.load(Ordering::Relaxed) && path.contains("cores.index.") && !path.contains(".tsv.sig") {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn failed_manifest_write_never_tears_cache_or_disables_rollback() {
    let (_dir, inner) = temp_fs("manifest-atomic");
    let fs = CountingFailFs { inner, fail_tsv_create: AtomicBool::new(false), creates: AtomicUsize::new(0) };
    let sync = test_sync();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let row = manifest_row("gambatte", &gb, "gambatte.kct", true);

    // Seed valid v2 manifest.
    let (tsv_v2, sig_v2, _) = signed_manifest(2_000, std::slice::from_ref(&row));
    let f2 = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_v2.clone()),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_v2.clone()),
    ]);
    sync.refresh_manifest(&fs, &f2, &never_stop).unwrap();

    // Identical re-sync skips rewriting SD entirely.
    let before = fs.creates.load(Ordering::Relaxed);
    let same = sync.refresh_manifest(&fs, &f2, &never_stop).unwrap();
    assert_eq!(same.signed_at, 2_000);
    assert_eq!(fs.creates.load(Ordering::Relaxed), before, "identical manifest must not rewrite SD");

    // Distinct manifest with identical signed_at is rejected as Rollback.
    let gb_old = build_fixture("gambatte", 1, false, 4096);
    let row_old = manifest_row("gambatte", &gb_old, "gambatte.kct", true);
    let (tsv_eq, sig_eq, _) = signed_manifest(2_000, &[row_old]);
    let feq = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_eq),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_eq),
    ]);
    assert_eq!(sync.refresh_manifest(&fs, &feq, &never_stop), Err(SyncError::Rollback));
    let kept = sync.cache().load_cached_manifest(&fs, sync.pubkey()).unwrap().unwrap();
    assert_eq!(kept.core("gambatte").unwrap().core_ver, 2);

    // StorageFull while saving v3 leaves v2 intact and rollback active.
    let (tsv_v3, sig_v3, _) = signed_manifest(3_000, std::slice::from_ref(&row));
    let f3 = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_v3),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_v3),
    ]);
    fs.fail_tsv_create.store(true, Ordering::Relaxed);
    assert!(sync.refresh_manifest(&fs, &f3, &never_stop).is_err());
    fs.fail_tsv_create.store(false, Ordering::Relaxed);

    // Cached v2 must still verify cleanly and reject v1 downgrade.
    let intact = sync.cache().load_cached_manifest(&fs, sync.pubkey()).unwrap().unwrap();
    assert_eq!(intact.signed_at, 2_000);
    let (tsv_v1, sig_v1, _) = signed_manifest(1_000, &[row]);
    let f1 = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv_v1),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig_v1),
    ]);
    assert_eq!(sync.refresh_manifest(&fs, &f1, &never_stop), Err(SyncError::Rollback));
}

#[test]
fn production_cores_url_is_safe_and_key_is_pinned() {
    assert!(is_safe_core_url(CORES_BASE_URL));
    assert_eq!(CORES_BASE_URL, "https://github.com/haritos90/kgb-cores/releases/latest/download");
    assert!(CoreSync::new(CORES_BASE_URL, signature::CORES_KEY.0, CoreCacheFs::default_root()).is_ok());
    assert_ne!(signature::CORES_KEY, signature::RELEASE_KEY);
    assert_ne!(signature::CORES_KEY, signature::EXTRAS_KEY);
}

#[test]
fn resolve_manifest_uses_verified_cache_offline_and_falls_back_cleanly() {
    let (_dir, fs) = temp_fs("manifest-resolve");
    let sync = test_sync();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let row = manifest_row("gambatte", &gb, "gambatte.kct", true);
    let (tsv, sig, _) = signed_manifest(1_700_000_800, &[row]);

    // Empty cache offline returns NoWifi without calling network.
    let empty_fetcher = MockFetcher::new(Vec::new());
    assert_eq!(
        sync.resolve_manifest_for_core(&fs, &empty_fetcher, "gambatte", false, &never_stop),
        Err(SyncError::Network(Failure::NoWifi))
    );
    assert_eq!(empty_fetcher.call_count(), 0);

    // Online fetch populates manifest cache.
    let online = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv.clone()),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), sig.clone()),
    ]);
    let loaded = sync.resolve_manifest_for_core(&fs, &online, "gambatte", true, &never_stop).unwrap();
    assert_eq!(loaded.signed_at, 1_700_000_800);
    assert_eq!(online.call_count(), 2);

    // Cached manifest and KCT succeed offline without network.
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    card::write_whole(&fs, &kct_path, &gb.bytes).unwrap();
    let broken = MockFetcher::new(Vec::new());
    let offline = sync.resolve_manifest_for_core(&fs, &broken, "gambatte", false, &never_stop).unwrap();
    assert_eq!(offline.signed_at, 1_700_000_800);
    assert_eq!(broken.call_count(), 0);

    // Transient manifest failure falls back to verified cache.
    fs.remove_file(&kct_path).unwrap();
    let failing = MockFetcher::new(Vec::new());
    let fallback = sync.resolve_manifest_for_core(&fs, &failing, "gambatte", true, &never_stop).unwrap();
    assert_eq!(fallback.signed_at, 1_700_000_800);
    assert_eq!(failing.call_count(), 1);

    // Bad signature during refresh is never bypassed by fallback.
    let mut bad_sig = sig;
    bad_sig[0] ^= 0xFF;
    let bad = MockFetcher::new(vec![
        (format!("{BASE_URL}/{MANIFEST_FILE}"), tsv),
        (format!("{BASE_URL}/{MANIFEST_SIG_FILE}"), bad_sig),
    ]);
    assert_eq!(sync.resolve_manifest_for_core(&fs, &bad, "gambatte", true, &never_stop), Err(SyncError::BadSignature));

    // Cancellation during resolve is honored immediately.
    let stop = AtomicBool::new(true);
    let cancelled = || stop.load(Ordering::Relaxed);
    assert_eq!(sync.resolve_manifest_for_core(&fs, &online, "gambatte", true, &cancelled), Err(SyncError::Cancelled));
}
