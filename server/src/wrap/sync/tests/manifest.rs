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
