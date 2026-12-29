use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex};

use super::*;
use crate::card;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::wrap::updates;

/// Fetcher that signals mid-stream and waits for release.
struct GatedFetcher {
    bytes: Vec<u8>,
    entered: Arc<(Mutex<bool>, Condvar)>,
    release: Arc<(Mutex<bool>, Condvar)>,
    calls: AtomicUsize,
}

impl GatedFetcher {
    fn new(bytes: Vec<u8>) -> GatedFetcher {
        GatedFetcher {
            bytes,
            entered: Arc::new((Mutex::new(false), Condvar::new())),
            release: Arc::new((Mutex::new(false), Condvar::new())),
            calls: AtomicUsize::new(0),
        }
    }

    fn wait_entered(&self) {
        let mut flag = self.entered.0.lock().unwrap();
        while !*flag {
            flag = self.entered.1.wait(flag).unwrap();
        }
    }

    fn let_finish(&self) {
        *self.release.0.lock().unwrap() = true;
        self.release.1.notify_all();
    }
}

impl CoreFetcher for GatedFetcher {
    fn fetch_small(&self, _url: &str, _max_bytes: usize, _stop: StopRef<'_>) -> Result<Vec<u8>, SyncError> {
        Err(SyncError::HttpStatus(404))
    }

    fn stream_to_writer(
        &self,
        _url: &str,
        _max_bytes: u64,
        writer: &mut dyn io::Write,
        stop: StopRef<'_>,
    ) -> Result<u64, SyncError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let half = self.bytes.len() / 2;
        writer.write_all(&self.bytes[..half]).map_err(|err| SyncError::Io(Failure::of_io(&err)))?;
        *self.entered.0.lock().unwrap() = true;
        self.entered.1.notify_all();
        let mut go = self.release.0.lock().unwrap();
        while !*go && !stop.is_stopped() {
            go = self.release.1.wait(go).unwrap();
        }
        drop(go);
        if stop.is_stopped() {
            return Err(SyncError::Cancelled);
        }
        writer.write_all(&self.bytes[half..]).map_err(|err| SyncError::Io(Failure::of_io(&err)))?;
        writer.flush().map_err(|err| SyncError::Io(Failure::of_io(&err)))?;
        Ok(self.bytes.len() as u64)
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn concurrent_shared_sync_serializes_same_core_and_prune_skips_active_part() {
    let (_dir, fs) = temp_fs("concurrent-shared");
    let fs = Arc::new(fs);
    let state = test_state();
    let sync = Arc::new(test_sync());
    let gb = build_fixture("gambatte", 2, false, 8_192);
    let (_, _, manifest) = signed_manifest(1_700_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);

    // Seed unrelated parts and obsolete KCT alongside active download.
    card::ensure_dirs(fs.as_ref(), sync.cache().root()).unwrap();
    let notes_part = format!("{}/notes.txt.part", sync.cache().root());
    let manifest_part = card::part_path(&sync.cache().manifest_bundle_path());
    let obsolete_kct = format!("{}/obsolete.kct", sync.cache().root());
    card::write_whole(fs.as_ref(), &notes_part, b"keep").unwrap();
    card::write_whole(fs.as_ref(), &manifest_part, b"keep").unwrap();
    card::write_whole(fs.as_ref(), &obsolete_kct, b"old").unwrap();

    let fetcher_a = Arc::new(GatedFetcher::new(gb.bytes.clone()));
    let (fs_a, state_a, sync_a, man_a, fa) =
        (fs.clone(), state.clone(), sync.clone(), manifest.clone(), fetcher_a.clone());
    let thread_a = std::thread::spawn(move || {
        sync_a.ensure_core_kct(fs_a.as_ref(), &state_a, fa.as_ref(), &core_req(&man_a, "gambatte", false), &never_stop)
    });

    // Wait until Thread A is actively streaming gambatte.
    fetcher_a.wait_entered();

    // Concurrent prune must skip active gambatte part and unrelated parts.
    let pruned = sync.cache().prune_unknown_kcts(fs.as_ref(), &manifest).unwrap();
    assert_eq!(pruned, 1, "only obsolete.kct should be pruned");
    assert!(fs.stat(&notes_part).is_ok());
    assert!(fs.stat(&manifest_part).is_ok());
    assert!(fs.stat(&obsolete_kct).is_err());

    // Thread B waits for Thread A and hits cache.
    let evil = vec![b'E'; gb.bytes.len()];
    let fetcher_b = Arc::new(MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), evil)]));
    let (fs_b, state_b, sync_b, man_b, fb) =
        (fs.clone(), state.clone(), sync.clone(), manifest.clone(), fetcher_b.clone());
    let thread_b = std::thread::spawn(move || {
        sync_b.ensure_core_kct(fs_b.as_ref(), &state_b, fb.as_ref(), &core_req(&man_b, "gambatte", false), &never_stop)
    });

    // Release Thread A and verify both succeed with valid bytes.
    fetcher_a.let_finish();
    let path_a = thread_a.join().unwrap().unwrap();
    let path_b = thread_b.join().unwrap().unwrap();
    assert_eq!(path_a, path_b);
    assert_eq!(fetcher_b.call_count(), 0, "second caller must reuse cached kct");
    assert_eq!(card::read_kept(fs.as_ref(), &path_a, 1_000_000).unwrap(), gb.bytes);
}

struct RenameGateFs {
    inner: HostFs,
    on_first_rename: Arc<Barrier>,
    after_corrupt_write: Arc<Barrier>,
    gated: AtomicBool,
}

impl Fs for RenameGateFs {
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
        if to.ends_with("gambatte.kct") && !self.gated.swap(true, Ordering::SeqCst) {
            self.on_first_rename.wait();
            self.after_corrupt_write.wait();
        }
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn unshared_concurrent_sync_cannot_promote_corrupt_staging_file() {
    let (_dir, inner) = temp_fs("concurrent-unshared");
    let on_rename = Arc::new(Barrier::new(2));
    let after_corrupt = Arc::new(Barrier::new(2));
    let fs = Arc::new(RenameGateFs {
        inner,
        on_first_rename: on_rename.clone(),
        after_corrupt_write: after_corrupt.clone(),
        gated: AtomicBool::new(false),
    });
    let state = test_state();
    let gb = build_fixture("gambatte", 2, false, 8_192);
    let (_, _, manifest) = signed_manifest(1_700_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);

    // Thread A downloads valid KCT and pauses before rename.
    let (fs_a, state_a, man_a, bytes_a) = (fs.clone(), state.clone(), manifest.clone(), gb.bytes.clone());
    let thread_a = std::thread::spawn(move || {
        let sync_a = test_sync();
        let good = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), bytes_a)]);
        sync_a.ensure_core_kct(fs_a.as_ref(), &state_a, &good, &core_req(&man_a, "gambatte", false), &never_stop)
    });

    // Wait until Thread A passed verification and stands before rename.
    on_rename.wait();

    // Thread B streams corrupt bytes on a separate CoreSync.
    let mut evil = vec![0xAA; gb.bytes.len()];
    evil[..4].copy_from_slice(b"EVIL");
    let sync_b = test_sync();
    let bad = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), evil)]);
    let res_b = sync_b.ensure_core_kct(fs.as_ref(), &state, &bad, &core_req(&manifest, "gambatte", false), &never_stop);
    assert_eq!(res_b, Err(SyncError::HashMismatch));

    // Release Thread A's rename and verify live KCT is intact.
    after_corrupt.wait();
    let path_a = thread_a.join().unwrap().unwrap();
    let entry = manifest.core("gambatte").unwrap();
    assert!(updates::verify_cached_kct(fs.as_ref(), &path_a, entry, &never_stop).unwrap());
    assert_eq!(card::read_kept(fs.as_ref(), &path_a, 1_000_000).unwrap(), gb.bytes);
}

#[test]
fn cleans_orphaned_kct_aside_files_after_replace_and_during_prune() {
    let (_dir, fs) = temp_fs("orphan-aside");
    let state = test_state();
    let sync = test_sync();
    let gb = build_fixture("gambatte", 2, false, 6_000);
    let (_, _, manifest) = signed_manifest(1_700_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);

    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    let gb_aside = card::aside_path(&kct_path);
    let old_aside = card::aside_path(&sync.cache().kct_path("obsolete").unwrap());
    let manifest_aside = card::aside_path(&sync.cache().manifest_bundle_path());
    card::write_whole(&fs, &gb_aside, b"stranded").unwrap();
    card::write_whole(&fs, &old_aside, b"stranded").unwrap();
    card::write_whole(&fs, &manifest_aside, b"manifest-aside").unwrap();

    // ensure_core_kct lands gambatte.kct and removes its orphaned aside.
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), gb.bytes)]);
    sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap();
    assert!(fs.stat(&gb_aside).is_err(), "ensure_core_kct must clean orphaned aside");

    // prune_unknown_kcts cleans obsolete KCT aside without touching manifest aside.
    let removed = sync.cache().prune_unknown_kcts(&fs, &manifest).unwrap();
    assert_eq!(removed, 1);
    assert!(fs.stat(&old_aside).is_err());
    assert!(fs.stat(&manifest_aside).is_ok());
}

struct QuotaOrFullFs {
    inner: HostFs,
    capacity: u64,
    fail_write_full: AtomicBool,
}

struct FullFileWrite;

impl FileWrite for FullFileWrite {
    fn write(&mut self, _buffer: &[u8]) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::StorageFull))
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

impl Fs for QuotaOrFullFs {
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
        if self.fail_write_full.load(Ordering::Relaxed) {
            return Ok(Box::new(FullFileWrite));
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
        let mut used = 0u64;
        let _ = self.inner.list("/3ds/kgb/cores", &mut |entry| {
            used += entry.size;
            true
        });
        Ok(Space { free: self.capacity.saturating_sub(used), total: self.capacity })
    }
}

#[test]
fn handles_directory_at_kct_path_leading_underscore_stale_part_space_and_sd_full() {
    let (_dir, inner) = temp_fs("p2-6-edges");
    let gb = build_fixture("gambatte", 2, false, 16_384);
    let kct_len = gb.bytes.len() as u64;
    let capacity = FREE_RESERVE_BYTES + kct_len + 4_096;
    let fs = QuotaOrFullFs { inner, capacity, fail_write_full: AtomicBool::new(false) };
    let state = test_state();
    let sync = test_sync();

    // Manifest entry with leading underscore path matches manifest rules.
    let (_, _, manifest) = signed_manifest(1_700_000_000, &[manifest_row("gambatte", &gb, "_gambatte.kct", true)]);

    // Directory at kct_path fails with NotAFile before hitting network.
    card::ensure_dirs(&fs, sync.cache().root()).unwrap();
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    fs.mkdir(&kct_path).unwrap();
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/_gambatte.kct"), gb.bytes.clone())]);
    assert_eq!(
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop),
        Err(SyncError::Io(Failure::NotAFile))
    );
    assert_eq!(fetcher.call_count(), 0);
    assert!(fs.stat(&kct_path).unwrap().is_folder);
    fs.remove_dir(&kct_path).unwrap();

    // Stale .kgb-part is cleared before Room::plan.
    let stale_part = format!("{}/gambatte.kct.kgb-part", sync.cache().root());
    card::write_whole(&fs, &stale_part, &vec![0u8; gb.bytes.len()]).unwrap();
    let path =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap();
    assert_eq!(path, kct_path);
    assert!(fs.stat(&stale_part).is_err());

    // Mid-stream StorageFull maps consistently to Failure::SdFull.
    fs.remove_file(&kct_path).unwrap();
    fs.fail_write_full.store(true, Ordering::Relaxed);
    let err =
        sync.ensure_core_kct(&fs, &state, &fetcher, &core_req(&manifest, "gambatte", false), &never_stop).unwrap_err();
    assert_eq!(err, SyncError::Io(Failure::SdFull));
}
