use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use sha2::{Digest, Sha256};

use super::mock::{MockInstalls, large_kct_bytes, temp_fs};
use super::sample_request;
use crate::failure::Failure;
use crate::host::HostSystem;
use crate::platform::{Entry, FileRead, FileWrite, Fs, InstallMode, Space, Titles};
use crate::wrap::cia::unsigned_cert_chain;
use crate::wrap::install::{GameOutcome, install_wrapped, update_core_batch};
use crate::wrap::kct::tests::{MemFile, build_kct_bytes, sample_exheader, valid_meta};
use crate::wrap::kct::{FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, FLAG_NEW_3DS_ONLY, Kct, STREAM_BUFFER_BYTES};
use crate::wrap::updates::{CoreUpdateBatch, InstalledWrapper};

struct StopAfterReads {
    bytes: Vec<u8>,
    code_end: u64,
    passes_done: usize,
    trigger_pass: usize,
    stop_flag: Arc<AtomicBool>,
}

impl FileRead for StopAfterReads {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = offset as usize;
        let rest = self.bytes.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        if offset + take as u64 >= self.code_end {
            self.passes_done += 1;
            if self.passes_done == self.trigger_pass {
                self.stop_flag.store(true, Ordering::SeqCst);
            }
        }
        Ok(take)
    }
}

#[test]
fn cancels_immediately_mid_write_all_without_spinning() {
    let (root, fs) = temp_fs("p0-write-all-cancel");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM").unwrap();

    let valid = large_kct_bytes(2, 0);
    let end = valid.len() as u64;
    let kct = Kct::read_from(&mut MemFile(valid.clone())).unwrap();
    let chain = unsigned_cert_chain();
    let id = 0x0004_0000_0F12_3400;
    let req = sample_request(id, InstallMode::Replace, true, &chain);

    // Cancel before header and banner write_all calls.
    for trigger_pass in [2usize, 3usize] {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_checks = Arc::new(AtomicUsize::new(0));
        let mut reader = StopAfterReads {
            bytes: valid.clone(),
            code_end: end,
            passes_done: 0,
            trigger_pass,
            stop_flag: stop_flag.clone(),
        };
        let mock = MockInstalls::default();
        let check_stop = || {
            if !stop_flag.load(Ordering::SeqCst) {
                return false;
            }
            // Release cap prevents hang if write_all retries.
            let seen = stop_checks.fetch_add(1, Ordering::SeqCst) + 1;
            seen <= 200
        };
        let result = install_wrapped(&fs, &mock, &kct, &mut reader, &req, &check_stop);
        let checks = stop_checks.load(Ordering::SeqCst);
        assert!(checks < 50, "write_all spun {checks} times on trigger_pass={trigger_pass}");
        assert_eq!(result, Err(Failure::Cancelled), "trigger_pass={trigger_pass}");
        let calls = mock.snapshot();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].cancelled && !calls[0].finished);
    }

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn rejects_malformed_0xa00_cert_chains_before_opening_am() {
    let (root, fs) = temp_fs("p1-cert-chain");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::create_dir_all(root.join("cache")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM").unwrap();

    let valid_kct = large_kct_bytes(2, 0);
    std::fs::write(root.join("cache/gambatte.kct"), &valid_kct).unwrap();
    let mut kct_file = MemFile(valid_kct.clone());
    let kct = Kct::read_from(&mut kct_file).unwrap();
    let id = 0x0004_0000_0F12_3400;

    let good = unsigned_cert_chain();
    let mut swapped = good.clone();
    let xs = good[0x400..0x700].to_vec();
    let cp = good[0x700..0xA00].to_vec();
    swapped[0x400..0x700].copy_from_slice(&cp);
    swapped[0x700..0xA00].copy_from_slice(&xs);

    let mut bad_sig_type = good.clone();
    bad_sig_type[3] = 0x04;

    let mut bad_key_type = good.clone();
    bad_key_type[0x400 + 0x140 + 0x43] = 0;

    let mut zero_sig = good.clone();
    zero_sig[4..0x204].fill(0);

    let mut zero_mod = good.clone();
    zero_mod[0x700 + 0x140 + 0x88..0x700 + 0x140 + 0x188].fill(0);

    let mut zero_exp = good.clone();
    zero_exp[0x400 + 0x140 + 0x188..0x400 + 0x140 + 0x18C].fill(0);

    let mock = MockInstalls::default();
    for bad in [vec![0u8; 0xA00], swapped, bad_sig_type, bad_key_type, zero_sig, zero_mod, zero_exp] {
        let req = sample_request(id, InstallMode::Replace, true, &bad);
        assert_eq!(
            install_wrapped(&fs, &mock, &kct, &mut kct_file, &req, &|| false),
            Err(Failure::CertificatesMissing)
        );
    }

    let batch = CoreUpdateBatch {
        core: "gambatte".to_string(),
        target_ver: 2,
        kct_name: "gambatte.kct".to_string(),
        kct_sha256: Sha256::digest(&valid_kct).into(),
        packed_bytes: valid_kct.len() as u64,
        games: vec![InstalledWrapper {
            title_id: id,
            core: "gambatte".to_string(),
            core_ver: 1,
            rom_path: "/roms/gb/Starlight Harbor.gb".to_string(),
            short_name: "Starlight Harbor".to_string(),
            long_name: "Starlight Harbor DX".to_string(),
            publisher: "Game Boy".to_string(),
            icon_rgb8: None,
        }],
    };
    let out = update_core_batch(&fs, &mock, "/cache/gambatte.kct", &batch, &[0u8; 0xA00], true, &|| false);
    assert_eq!(out.template_error, Some(Failure::CertificatesMissing));
    assert!(mock.snapshot().is_empty());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn preserves_existing_title_in_replace_mode_when_code_is_corrupted_or_truncated() {
    let (root, fs) = temp_fs("p1-replace-preserve");
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Starlight Harbor.gb"), b"ROM").unwrap();

    let system = HostSystem::default();
    let chain = unsigned_cert_chain();
    let id = 0x0004_0000_0F12_3400;

    // Install v1 cleanly first.
    let v1_bytes = large_kct_bytes(1, 0);
    let mut v1_file = MemFile(v1_bytes);
    let v1_kct = Kct::read_from(&mut v1_file).unwrap();
    let req = sample_request(id, InstallMode::Replace, true, &chain);
    install_wrapped(&fs, &system, &v1_kct, &mut v1_file, &req, &|| false).unwrap();
    let installed = system.titles(false).unwrap();
    assert_eq!(installed.len(), 1);
    assert_eq!((installed[0].id, installed[0].version), (id, 1));

    // Corrupted code must fail before deleting existing title.
    let mut bad_bytes = large_kct_bytes(2, 0);
    *bad_bytes.last_mut().unwrap() ^= 0x55;
    let mut bad_file = MemFile(bad_bytes);
    let bad_kct = Kct::read_from(&mut bad_file).unwrap();
    assert_eq!(install_wrapped(&fs, &system, &bad_kct, &mut bad_file, &req, &|| false), Err(Failure::HashMismatch));

    let surviving = system.titles(false).unwrap();
    assert_eq!(surviving.len(), 1, "existing title must survive corrupt Replace");
    assert_eq!((surviving[0].id, surviving[0].version), (id, 1));

    // Truncated kct_file must fail before deleting existing title.
    let good_v2 = large_kct_bytes(2, 0);
    let v2_kct = Kct::read_from(&mut MemFile(good_v2.clone())).unwrap();
    let mut trunc_file = MemFile(good_v2[..good_v2.len() - 10].to_vec());
    assert_eq!(install_wrapped(&fs, &system, &v2_kct, &mut trunc_file, &req, &|| false), Err(Failure::InvalidData));
    assert_eq!(system.titles(false).unwrap().len(), 1);
    std::fs::remove_dir_all(&root).ok();
}

struct SwapOnHeaderRead {
    evil: Vec<u8>,
    clean: Vec<u8>,
    swapped: bool,
}

impl FileRead for SwapOnHeaderRead {
    fn size(&self) -> u64 {
        self.clean.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let src = if self.swapped { &self.clean } else { &self.evil };
        let start = offset as usize;
        let rest = src.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        if !self.swapped && start + take >= 2000 {
            self.swapped = true;
        }
        Ok(take)
    }
}

struct SwapFs<F> {
    inner: F,
    evil: Vec<u8>,
    clean: Vec<u8>,
}

impl<F: Fs> Fs for SwapFs<F> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if crate::paths::has_extension(path, &["kct"]) {
            return Ok(Box::new(SwapOnHeaderRead {
                evil: self.evil.clone(),
                clean: self.clean.clone(),
                swapped: false,
            }));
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

#[test]
fn blocks_open_batch_header_toctou_and_reports_hash_mismatch_on_corrupt_cache() {
    let (root, host_fs) = temp_fs("p2-batch-toctou");
    std::fs::create_dir_all(root.join("cache")).unwrap();
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/Amber.gb"), b"ROM").unwrap();

    // Same-length clean vs tampered ExHeader (soc:U swapped for hid:U).
    let code: Vec<u8> = (0..(STREAM_BUFFER_BYTES + 123)).map(|i| (i % 251) as u8).collect();
    let flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    let clean_exh = sample_exheader(&["APT:U", "fs:USER", "ps:ps", "soc:U"], 0x03);
    let clean_meta = valid_meta(3, "APT:U,fs:USER,ps:ps,soc:U");
    let clean = build_kct_bytes(3, flags, &clean_meta, &clean_exh, &code, 100_000);

    let evil_exh = sample_exheader(&["APT:U", "fs:USER", "hid:U", "ps:ps"], 0x03);
    let evil_meta = valid_meta(3, "APT:U,fs:USER,hid:U,ps:ps");
    let evil = build_kct_bytes(3, flags, &evil_meta, &evil_exh, &code, 100_000);
    assert_eq!(clean.len(), evil.len());

    std::fs::write(root.join("cache/gambatte.kct"), &clean).unwrap();
    let swap_fs = SwapFs { inner: host_fs, evil, clean: clean.clone() };
    let chain = unsigned_cert_chain();
    let batch = CoreUpdateBatch {
        core: "gambatte".to_string(),
        target_ver: 3,
        kct_name: "gambatte.kct".to_string(),
        kct_sha256: Sha256::digest(&clean).into(),
        packed_bytes: clean.len() as u64,
        games: vec![InstalledWrapper {
            title_id: 0x0004_0000_0F10_0000,
            core: "gambatte".to_string(),
            core_ver: 1,
            rom_path: "/roms/gb/Amber.gb".to_string(),
            short_name: "Amber".to_string(),
            long_name: "Amber DX".to_string(),
            publisher: "Game Boy".to_string(),
            icon_rgb8: None,
        }],
    };
    let mock = MockInstalls::default();
    let out = update_core_batch(&swap_fs, &mock, "/cache/gambatte.kct", &batch, &chain, true, &|| false);
    assert_eq!(out.template_error, Some(Failure::HashMismatch));
    assert!(mock.snapshot().is_empty());

    // Corrupted header reports HashMismatch instead of NeedsNewConsole.
    let mut corrupt = clean.clone();
    let n3ds_flags = (flags | FLAG_NEW_3DS_ONLY).to_le_bytes();
    corrupt[0x08..0x0C].copy_from_slice(&n3ds_flags);
    std::fs::write(root.join("cache/corrupt.kct"), &corrupt).unwrap();
    let out_corrupt = update_core_batch(&swap_fs.inner, &mock, "/cache/corrupt.kct", &batch, &chain, false, &|| false);
    assert_eq!(out_corrupt.template_error, Some(Failure::HashMismatch));
    assert!(mock.snapshot().is_empty());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn guards_batch_game_core_and_version_and_counts_mid_stream_cancel() {
    let (root, fs) = temp_fs("p2-batch-guards");
    std::fs::create_dir_all(root.join("cache")).unwrap();
    std::fs::create_dir_all(root.join("roms/gb")).unwrap();
    std::fs::write(root.join("roms/gb/One.gb"), b"ROM-1").unwrap();
    std::fs::write(root.join("roms/gb/Two.gb"), b"ROM-2").unwrap();
    std::fs::write(root.join("roms/gb/Three.gb"), b"ROM-3").unwrap();

    let kct_bytes = large_kct_bytes(3, 0);
    std::fs::write(root.join("cache/gambatte.kct"), &kct_bytes).unwrap();
    let chain = unsigned_cert_chain();
    let mk_game = |title_id, core: &str, core_ver, rom: &str| InstalledWrapper {
        title_id,
        core: core.to_string(),
        core_ver,
        rom_path: rom.to_string(),
        short_name: "Game".to_string(),
        long_name: "Game DX".to_string(),
        publisher: "Studio".to_string(),
        icon_rgb8: None,
    };

    // Core mismatch and non-upgrade versions fail before AM.
    let guarded = CoreUpdateBatch {
        core: "gambatte".to_string(),
        target_ver: 3,
        kct_name: "gambatte.kct".to_string(),
        kct_sha256: Sha256::digest(&kct_bytes).into(),
        packed_bytes: kct_bytes.len() as u64,
        games: vec![
            mk_game(0x0004_0000_0F11_0000, "gambatte", 1, "/roms/gb/One.gb"),
            mk_game(0x0004_0000_0F22_0000, "snes9x", 1, "/roms/gb/Two.gb"),
            mk_game(0x0004_0000_0F33_0000, "gambatte", 3, "/roms/gb/Two.gb"),
            mk_game(0x0004_0000_0F44_0000, "gambatte", 5, "/roms/gb/Three.gb"),
        ],
    };
    let mock = MockInstalls::default();
    let out = update_core_batch(&fs, &mock, "/cache/gambatte.kct", &guarded, &chain, true, &|| false);
    assert_eq!((out.updated_count(), out.failed_count(), out.cancelled_count()), (1, 3, 0));
    assert_eq!(out.results[1].outcome, GameOutcome::Failed(Failure::InvalidData));
    assert_eq!(out.results[2].outcome, GameOutcome::Failed(Failure::InvalidData));
    assert_eq!(out.results[3].outcome, GameOutcome::Failed(Failure::InvalidData));
    assert_eq!(mock.snapshot().len(), 1);

    // Interrupted games count as cancelled, never as failed.
    let three = CoreUpdateBatch {
        games: vec![
            mk_game(0x0004_0000_0F11_0000, "gambatte", 1, "/roms/gb/One.gb"),
            mk_game(0x0004_0000_0F22_0000, "gambatte", 1, "/roms/gb/Two.gb"),
            mk_game(0x0004_0000_0F33_0000, "gambatte", 1, "/roms/gb/Three.gb"),
        ],
        ..guarded
    };
    let stop_flag = Arc::new(AtomicBool::new(false));
    let mock_cancel = MockInstalls::default();
    *mock_cancel.stop_after_write_call.lock().unwrap() = Some((1, stop_flag.clone()));
    let check_stop = || stop_flag.load(Ordering::SeqCst);
    let out_cancel = update_core_batch(&fs, &mock_cancel, "/cache/gambatte.kct", &three, &chain, true, &check_stop);
    assert_eq!((out_cancel.updated_count(), out_cancel.failed_count(), out_cancel.cancelled_count()), (0, 0, 3));
    assert_eq!(out_cancel.results[0].outcome, GameOutcome::Failed(Failure::Cancelled));
    assert_eq!(out_cancel.results[1].outcome, GameOutcome::SkippedCancelled);
    assert_eq!(out_cancel.results[2].outcome, GameOutcome::SkippedCancelled);
    assert_eq!(mock_cancel.snapshot().len(), 1);
    assert!(mock_cancel.snapshot()[0].cancelled && !mock_cancel.snapshot()[0].finished);

    std::fs::remove_dir_all(&root).ok();
}
