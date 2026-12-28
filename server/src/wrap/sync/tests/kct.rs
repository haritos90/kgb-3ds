use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::card;
use crate::failure::Failure;
use crate::platform::{Fs, Space};

#[test]
fn cache_hit_makes_zero_network_calls_and_o3ds_rejects_n3ds_core_before_network() {
    let (_dir, fs) = temp_fs("kct-hit-o3ds");
    let state = test_state();
    let sync = test_sync();
    let gb = build_fixture("gambatte", 2, false, 6_000);
    let snes = build_fixture("snes9x", 3, true, 6_000);
    let rows =
        [manifest_row("gambatte", &gb, "gambatte.kct", true), manifest_row("snes9x", &snes, "snes9x.kct", false)];
    let (_, _, manifest) = signed_manifest(1_700_000_000, &rows);

    // Seed verified gambatte.kct in cache.
    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    let gb_path = sync.cache().kct_path("gambatte").unwrap();
    card::write_whole(&fs, &gb_path, &gb.bytes).unwrap();

    // Cache hit makes zero network calls.
    let fetcher = MockFetcher::new(Vec::new());
    let path =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap();
    assert_eq!(path, gb_path);
    assert_eq!(fetcher.call_count(), 0);

    // Old 3DS rejects N3DS-only core before network.
    let err =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "snes9x", false), &never_stop).unwrap_err();
    assert_eq!(err, SyncError::NeedsNewConsole);
    assert_eq!(fetcher.call_count(), 0);

    // Unknown core and invalid core key fail before network.
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "missing_core", true), &never_stop),
        Err(SyncError::CoreMissing)
    );
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "../evil", true), &never_stop),
        Err(SyncError::InvalidPath)
    );
    assert_eq!(fetcher.call_count(), 0);
}

#[test]
fn streams_verifies_kct_and_atomically_replaces_existing_cache() {
    let (_dir, fs) = temp_fs("kct-stream-ok");
    let state = test_state();
    let sync = test_sync();
    let old_gb = build_fixture("gambatte", 1, false, 4_096);
    let new_gb = build_fixture("gambatte", 2, false, 12_345);
    let row = manifest_row("gambatte", &new_gb, "gambatte.kct", true);
    let (_, _, manifest) = signed_manifest(1_700_000_100, &[row]);

    // Seed older version to test atomic replacement.
    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    card::write_whole(&fs, &kct_path, &old_gb.bytes).unwrap();

    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), new_gb.bytes.clone())]);
    let path =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap();
    assert_eq!(path, kct_path);
    assert_eq!(fetcher.call_count(), 1);
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), new_gb.bytes);
    assert!(fs.stat(&card::part_path(&kct_path)).is_err(), "part file removed after swap");
}

#[test]
fn corrupt_oversized_and_mismatched_kct_delete_part_and_keep_existing_cache() {
    let (_dir, fs) = temp_fs("kct-reject");
    let state = test_state();
    let sync = test_sync();
    let existing = build_fixture("gambatte", 1, false, 4_096);
    let target = build_fixture("gambatte", 2, false, 8_192);
    let row = manifest_row("gambatte", &target, "gambatte.kct", true);
    let (_, _, manifest) = signed_manifest(1_700_000_200, &[row]);

    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    let part_path = card::part_path(&kct_path);
    card::write_whole(&fs, &kct_path, &existing.bytes).unwrap();

    // Bad SHA-256 deletes .part and keeps existing cache intact.
    let mut bad_sha = target.bytes.clone();
    *bad_sha.last_mut().unwrap() ^= 0xFF;
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), bad_sha)]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop),
        Err(SyncError::HashMismatch)
    );
    assert!(fs.stat(&part_path).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);

    // Truncated stream fails with HashMismatch and cleans .part.
    let truncated = target.bytes[..target.bytes.len() - 10].to_vec();
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), truncated)]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop),
        Err(SyncError::HashMismatch)
    );
    assert!(fs.stat(&part_path).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);

    // Oversized stream aborts mid-stream and cleans .part.
    let mut oversized = target.bytes.clone();
    oversized.extend_from_slice(&[0u8; 2048]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), oversized)]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop),
        Err(SyncError::TooLarge)
    );
    assert!(fs.stat(&part_path).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);

    // Mismatched KCT metadata fails before rename.
    let wrong_core = build_fixture("fceumm", 2, false, 8_192);
    let mut forged_row = manifest_row("gambatte", &wrong_core, "gambatte.kct", true);
    forged_row = forged_row.replace("core\tfceumm", "core\tgambatte");
    let (_, _, bad_manifest) = signed_manifest(1_700_000_300, &[forged_row]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), wrong_core.bytes)]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&bad_manifest, "gambatte", false), &never_stop),
        Err(SyncError::KctMismatch)
    );
    assert!(fs.stat(&part_path).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);

    // Corrupted `.code` payload bytes fail before rename.
    let mut corrupt_code = target.bytes.clone();
    *corrupt_code.last_mut().unwrap() ^= 0x55;
    let corrupt_fix = KctFixture {
        kct_sha256: Sha256::digest(&corrupt_code).into(),
        code_blz_bytes: target.code_blz_bytes,
        code_sha256: target.code_sha256,
        exheader_sha256: target.exheader_sha256,
        core_ver: target.core_ver,
        flags: target.flags,
        bytes: corrupt_code.clone(),
    };
    let (_, _, code_manifest) =
        signed_manifest(1_700_000_400, &[manifest_row("gambatte", &corrupt_fix, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), corrupt_code)]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&code_manifest, "gambatte", false), &never_stop),
        Err(SyncError::KctMismatch)
    );
    assert!(fs.stat(&part_path).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);

    // Invalid KCT magic fails before rename.
    let mut bad_magic = target.bytes.clone();
    bad_magic[..4].copy_from_slice(b"NOPE");
    let magic_fix = KctFixture { kct_sha256: Sha256::digest(&bad_magic).into(), bytes: bad_magic.clone(), ..target };
    let (_, _, magic_manifest) =
        signed_manifest(1_700_000_450, &[manifest_row("gambatte", &magic_fix, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), bad_magic)]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&magic_manifest, "gambatte", false), &never_stop),
        Err(SyncError::KctMismatch)
    );
    assert!(fs.stat(&part_path).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);

    // N3DS-only KCT under O3DS row fails cleanly.
    let n3ds_kct = build_fixture("gambatte", 2, true, 8_192);
    let smuggled = KctFixture {
        kct_sha256: n3ds_kct.kct_sha256,
        code_blz_bytes: n3ds_kct.code_blz_bytes,
        code_sha256: n3ds_kct.code_sha256,
        exheader_sha256: n3ds_kct.exheader_sha256,
        core_ver: n3ds_kct.core_ver,
        flags: FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC,
        bytes: n3ds_kct.bytes.clone(),
    };
    let (_, _, smuggled_manifest) =
        signed_manifest(1_700_000_460, &[manifest_row("gambatte", &smuggled, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), n3ds_kct.bytes)]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&smuggled_manifest, "gambatte", false), &never_stop),
        Err(SyncError::NeedsNewConsole)
    );
    assert!(fs.stat(&part_path).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);
}

struct MidStreamCancelFetcher {
    bytes: Vec<u8>,
    cancel_after_chunks: usize,
    stop: AtomicBool,
    writes: AtomicUsize,
}

impl CoreFetcher for MidStreamCancelFetcher {
    fn fetch_small(&self, _url: &str, _max_bytes: usize, _stop: StopCheck<'_>) -> Result<Vec<u8>, SyncError> {
        Err(SyncError::HttpStatus(404))
    }

    fn stream_to_writer(
        &self,
        _url: &str,
        _max_bytes: u64,
        writer: &mut dyn io::Write,
        _stop: StopCheck<'_>,
    ) -> Result<u64, SyncError> {
        let mut total = 0u64;
        for chunk in self.bytes.chunks(512) {
            let sent = self.writes.fetch_add(1, Ordering::Relaxed);
            if sent >= self.cancel_after_chunks {
                self.stop.store(true, Ordering::Relaxed);
            }
            writer.write_all(chunk).map_err(|err| match Failure::of_io(&err) {
                Failure::Cancelled => SyncError::Cancelled,
                fail => SyncError::Io(fail),
            })?;
            total += chunk.len() as u64;
        }
        Ok(total)
    }
}

#[test]
fn mid_stream_stop_deletes_part_without_spinning_and_preserves_cache() {
    let (_dir, fs) = temp_fs("kct-cancel");
    let state = test_state();
    let sync = test_sync();
    let existing = build_fixture("gambatte", 1, false, 4_096);
    let target = build_fixture("gambatte", 2, false, 32_768);
    let (_, _, manifest) = signed_manifest(1_700_000_500, &[manifest_row("gambatte", &target, "gambatte.kct", true)]);

    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    card::write_whole(&fs, &kct_path, &existing.bytes).unwrap();

    let fetcher = MidStreamCancelFetcher {
        bytes: target.bytes,
        cancel_after_chunks: 3,
        stop: AtomicBool::new(false),
        writes: AtomicUsize::new(0),
    };
    let stop_fn = || fetcher.stop.load(Ordering::Relaxed);
    let err =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &stop_fn).unwrap_err();
    assert_eq!(err, SyncError::Cancelled);
    assert_eq!(fetcher.writes.load(Ordering::Relaxed), 4, "aborts immediately without spinning");
    assert!(fs.stat(&card::part_path(&kct_path)).is_err());
    assert_eq!(card::read_kept(&fs, &kct_path, 1_000_000).unwrap(), existing.bytes);
}

#[test]
fn full_sd_card_rejects_before_hitting_network() {
    let (_dir, base_fs) = temp_fs("kct-full");
    let fs = base_fs.with_space(Space { free: 1024, total: 1024 });
    let state = test_state();
    let sync = test_sync();
    let target = build_fixture("gambatte", 2, false, 8_192);
    let (_, _, manifest) = signed_manifest(1_700_000_600, &[manifest_row("gambatte", &target, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), target.bytes)]);

    let err =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap_err();
    assert_eq!(err, SyncError::Io(Failure::SdFull));
    assert_eq!(fetcher.call_count(), 0);
}
