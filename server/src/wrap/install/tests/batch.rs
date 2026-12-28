use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use sha2::{Digest, Sha256};

use super::mock::{MockInstalls, large_kct_bytes, temp_fs};
use crate::failure::Failure;
use crate::platform::{Entry, FileRead, FileWrite, Fs, InstallMode, Space};
use crate::wrap::cia::unsigned_cert_chain;
use crate::wrap::install::{GameOutcome, update_core_batch};
use crate::wrap::kct::FLAG_NEW_3DS_ONLY;
use crate::wrap::updates::{CoreUpdateBatch, InstalledWrapper};

struct CountingFs<F> {
    inner: F,
    kct_opens: AtomicUsize,
}

impl<F: Fs> Fs for CountingFs<F> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if crate::paths::has_extension(path, &["kct"]) {
            self.kct_opens.fetch_add(1, Ordering::SeqCst);
        }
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
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

fn game(title_id: u64, rom_path: &str, name: &str) -> InstalledWrapper {
    InstalledWrapper {
        title_id,
        core: "gambatte".to_string(),
        core_ver: 1,
        rom_path: rom_path.to_string(),
        short_name: name.to_string(),
        long_name: format!("{name} DX"),
        publisher: "Game Boy".to_string(),
        icon_rgb8: None,
    }
}

fn sample_batch(kct_bytes: &[u8], core: &str, target_ver: u16, games: Vec<InstalledWrapper>) -> CoreUpdateBatch {
    CoreUpdateBatch {
        core: core.to_string(),
        target_ver,
        kct_name: format!("{core}.kct"),
        kct_sha256: Sha256::digest(kct_bytes).into(),
        packed_bytes: kct_bytes.len() as u64,
        games,
    }
}

#[test]
fn updates_batch_with_overwrite_single_kct_open_and_survives_missing_rom() {
    let (root, host_fs) = temp_fs("batch-missing-rom");
    std::fs::create_dir_all(root.join("cache")).unwrap();
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Amber Lantern.gb"), b"ROM-1").unwrap();
    std::fs::write(root.join("roms/gb/Silver Comet.gb"), b"ROM-3").unwrap();

    let kct_bytes = large_kct_bytes(3, 0);
    std::fs::write(root.join("cache/gambatte.kct"), &kct_bytes).unwrap();
    let fs = CountingFs { inner: host_fs, kct_opens: AtomicUsize::new(0) };

    let id_one = 0x0004_0000_0F10_0000;
    let id_two = 0x0004_0000_0F20_0000;
    let id_three = 0x0004_0000_0F30_0000;
    let batch = sample_batch(
        &kct_bytes,
        "gambatte",
        3,
        vec![
            game(id_one, "/roms/gb/Amber Lantern.gb", "Amber Lantern"),
            game(id_two, "/roms/gb/Missing Pebble.gb", "Missing Pebble"),
            game(id_three, "/roms/gb/Silver Comet.gb", "Silver Comet"),
        ],
    );
    let chain = unsigned_cert_chain();
    let mock = MockInstalls::default();

    let outcome = update_core_batch(&fs, &mock, "/cache/gambatte.kct", &batch, &chain, false, &|| false);
    assert_eq!(outcome.template_error, None);
    assert_eq!((outcome.updated_count(), outcome.failed_count(), outcome.cancelled_count()), (2, 1, 0));
    assert_eq!(fs.kct_opens.load(Ordering::SeqCst), 1);

    assert_eq!(outcome.results[0].title_id, id_one);
    assert!(matches!(outcome.results[0].outcome, GameOutcome::Updated(_)));
    assert_eq!(outcome.results[1].title_id, id_two);
    assert_eq!(outcome.results[1].outcome, GameOutcome::Failed(Failure::NotFound));
    assert_eq!(outcome.results[2].title_id, id_three);
    assert!(matches!(outcome.results[2].outcome, GameOutcome::Updated(_)));

    let calls = mock.snapshot();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|call| call.mode == InstallMode::Overwrite && call.finished && !call.cancelled));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn stops_cleanly_between_games_on_cancellation_and_rejects_mismatched_kct() {
    let (root, fs) = temp_fs("batch-cancel-mismatch");
    std::fs::create_dir_all(root.join("cache")).unwrap();
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/First.gb"), b"ROM-1").unwrap();
    std::fs::write(root.join("roms/gb/Second.gb"), b"ROM-2").unwrap();
    std::fs::write(root.join("roms/gb/Third.gb"), b"ROM-3").unwrap();

    let kct_bytes = large_kct_bytes(3, 0);
    std::fs::write(root.join("cache/gambatte.kct"), &kct_bytes).unwrap();
    let chain = unsigned_cert_chain();

    let games = vec![
        game(0x0004_0000_0F11_0000, "/roms/gb/First.gb", "First"),
        game(0x0004_0000_0F22_0000, "/roms/gb/Second.gb", "Second"),
        game(0x0004_0000_0F33_0000, "/roms/gb/Third.gb", "Third"),
    ];
    let batch = sample_batch(&kct_bytes, "gambatte", 3, games.clone());

    // Flip cancel after first game finishes, before second game starts.
    let mock = MockInstalls::default();
    let calls_ref = mock.calls.clone();
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_check = || {
        if calls_ref.lock().unwrap().iter().any(|call| call.finished) {
            stop_flag.store(true, Ordering::SeqCst);
        }
        stop_flag.load(Ordering::SeqCst)
    };
    let outcome = update_core_batch(&fs, &mock, "/cache/gambatte.kct", &batch, &chain, true, &stop_check);
    assert_eq!(outcome.template_error, None);
    assert_eq!((outcome.updated_count(), outcome.failed_count(), outcome.cancelled_count()), (1, 0, 2));
    assert!(matches!(outcome.results[0].outcome, GameOutcome::Updated(_)));
    assert_eq!(outcome.results[1].outcome, GameOutcome::SkippedCancelled);
    assert_eq!(outcome.results[2].outcome, GameOutcome::SkippedCancelled);
    assert_eq!(mock.snapshot().len(), 1);

    // Mismatched expected core_ver fails before touching AM.
    let wrong_ver = sample_batch(&kct_bytes, "gambatte", 4, games.clone());
    let mock_ver = MockInstalls::default();
    let bad_ver = update_core_batch(&fs, &mock_ver, "/cache/gambatte.kct", &wrong_ver, &chain, true, &|| false);
    assert_eq!(bad_ver.template_error, Some(Failure::InvalidData));
    assert_eq!(bad_ver.failed_count(), 3);
    assert!(mock_ver.snapshot().is_empty());

    // Mismatched expected core name fails before touching AM.
    let wrong_core = sample_batch(&kct_bytes, "snes9x", 3, games.clone());
    let mock_core = MockInstalls::default();
    let bad_core = update_core_batch(&fs, &mock_core, "/cache/gambatte.kct", &wrong_core, &chain, true, &|| false);
    assert_eq!(bad_core.template_error, Some(Failure::InvalidData));
    assert!(mock_core.snapshot().is_empty());

    // Tampered KCT hash fails closed before touching AM.
    let mut wrong_hash = sample_batch(&kct_bytes, "gambatte", 3, games.clone());
    wrong_hash.kct_sha256[0] ^= 0xFF;
    let mock_hash = MockInstalls::default();
    let bad_hash = update_core_batch(&fs, &mock_hash, "/cache/gambatte.kct", &wrong_hash, &chain, true, &|| false);
    assert_eq!(bad_hash.template_error, Some(Failure::HashMismatch));
    assert_eq!(bad_hash.failed_count(), 3);
    assert!(mock_hash.snapshot().is_empty());

    // New-3DS-only KCT on Old 3DS fails before touching AM.
    let n3ds_bytes = large_kct_bytes(3, FLAG_NEW_3DS_ONLY);
    std::fs::write(root.join("cache/n3ds.kct"), &n3ds_bytes).unwrap();
    let n3ds_batch = sample_batch(&n3ds_bytes, "gambatte", 3, games);
    let mock_hw = MockInstalls::default();
    let bad_hw = update_core_batch(&fs, &mock_hw, "/cache/n3ds.kct", &n3ds_batch, &chain, false, &|| false);
    assert_eq!(bad_hw.template_error, Some(Failure::NeedsNewConsole));
    assert!(mock_hw.snapshot().is_empty());

    std::fs::remove_dir_all(&root).ok();
}
