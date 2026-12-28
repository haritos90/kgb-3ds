use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::card;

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

    // Write corrupt cached files first.
    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    card::write_whole(&fs, &sync.cache().manifest_path(), b"corrupt").unwrap();
    card::write_whole(&fs, &sync.cache().manifest_sig_path(), &[0u8; 64]).unwrap();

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
