use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::hex;
use crate::host::HostFs;
use crate::platform::{Entry, FileWrite, Space};
use crate::title_id;
use crate::wrap::manifest::{HEADER, Manifest};

fn hex_lower(bytes: &[u8]) -> String {
    hex(bytes).to_ascii_lowercase()
}

fn manifest_with(gb_bytes: u64, gb_sha: &[u8; 32], snes_bytes: u64, snes_sha: &[u8; 32]) -> Manifest {
    let code_sha = "2".repeat(64);
    let exh_sha = "3".repeat(64);
    let gb_blz = gb_bytes.saturating_sub(2400).max(1);
    let snes_blz = snes_bytes.saturating_sub(2400).max(1);
    let tsv = format!(
        "{HEADER}\n\
         meta\tschema_version\t1\t0\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t0\t\n\
         meta\tra_rev\t25c29457b6d21076e1c79d9b3b07d63945a24301\t0\t0\t0\t0\t\n\
         core\tfceumm\t{code_sha}\t4000000\t2002400\t4\t0x0011\tpath=fceumm.kct;code_blz_bytes=2000000;code_sha256={code_sha};exheader_sha256={exh_sha};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=1111111222222233333334444444555555566666;license=GPL-2.0;o3ds_ok=1;systems=nes\n\
         core\tgambatte\t{}\t5558272\t{gb_bytes}\t3\t0x0011\tpath=gambatte.kct;code_blz_bytes={gb_blz};code_sha256={code_sha};exheader_sha256={exh_sha};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a;license=GPL-2.0;o3ds_ok=1;systems=gb,gbc\n\
         core\tsnes9x\t{}\t6000000\t{snes_bytes}\t2\t0x0013\tpath=snes9x.kct;code_blz_bytes={snes_blz};code_sha256={code_sha};exheader_sha256={exh_sha};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=abcdef1234567890abcdef1234567890abcdef12;license=Non-commercial;o3ds_ok=0;systems=snes\n",
        hex_lower(gb_sha),
        hex_lower(snes_sha),
    );
    Manifest::parse(&tsv).unwrap()
}

fn wrapper(title_id: u64, core: &str, core_ver: u16, name: &str) -> InstalledWrapper {
    InstalledWrapper {
        title_id,
        core: core.to_string(),
        core_ver,
        rom_path: format!("/roms/{core}/{name}.rom"),
        short_name: name.to_string(),
        long_name: format!("{name} DX"),
        publisher: "Studio".to_string(),
        icon_rgb8: None,
    }
}

fn temp_fs(label: &str) -> (PathBuf, HostFs) {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"), PathBuf::from);
    let root = target.join("wrap-updates-unit").join(label);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = HostFs::new(&root).unwrap();
    (root, fs)
}

#[test]
fn plans_sorted_batches_filtering_hardware_versions_and_unsafe_ids() {
    let manifest = manifest_with(300_000, &[0x11; 32], 400_000, &[0x44; 32]);
    let installed = vec![
        wrapper(0x0004_0000_0F30_0000, "gambatte", 1, "Amber Lantern"),
        wrapper(0x0004_0000_0F10_0000, "gambatte", 2, "Pebble Quest"),
        wrapper(0x0004_0000_0F20_0000, "gambatte", 3, "Current Harbor"),
        wrapper(0x0004_0000_0F21_0000, "gambatte", 5, "Future Harbor"),
        wrapper(0x0004_0000_0F40_0000, "snes9x", 1, "Silver Comet"),
        wrapper(0x0004_0000_0F50_0000, "fceumm", 2, "Moss Valley"),
        wrapper(0x0004_0000_0F60_0000, "unknown_core", 1, "Lost Beacon"),
        wrapper(title_id::OWN, "gambatte", 1, "Self Title"),
        wrapper(0x0004_0000_0F11_1101, "gambatte", 1, "Nonzero Variation"),
        wrapper(0x0004_0000_0005_5D00, "gambatte", 1, "Outside Range"),
    ];

    // Old 3DS never receives New-3DS-only core updates.
    let o3ds_plan = CoreUpdatePlan::build(&installed, &manifest, false);
    assert!(!o3ds_plan.is_empty());
    assert_eq!(o3ds_plan.batches.len(), 2);
    assert_eq!(o3ds_plan.batches[0].core, "fceumm");
    assert_eq!(o3ds_plan.batches[0].target_ver, 4);
    assert_eq!(o3ds_plan.batches[0].kct_name, "fceumm.kct");
    assert_eq!(o3ds_plan.batches[0].games.len(), 1);
    assert_eq!(o3ds_plan.batches[0].games[0].title_id, 0x0004_0000_0F50_0000);

    assert_eq!(o3ds_plan.batches[1].core, "gambatte");
    assert_eq!(o3ds_plan.batches[1].target_ver, 3);
    assert_eq!(o3ds_plan.batches[1].packed_bytes, 300_000);
    assert_eq!(o3ds_plan.batches[1].kct_sha256, [0x11; 32]);
    let gb_ids: Vec<u64> = o3ds_plan.batches[1].games.iter().map(|game| game.title_id).collect();
    assert_eq!(gb_ids, [0x0004_0000_0F10_0000, 0x0004_0000_0F30_0000]);
    assert_eq!(o3ds_plan.game_count(), 3);
    assert_eq!(o3ds_plan.total_packed_bytes(), 2_002_400 + 300_000);

    // New 3DS includes the New-3DS-only snes9x batch.
    let n3ds_plan = CoreUpdatePlan::build(&installed, &manifest, true);
    let batch_cores: Vec<&str> = n3ds_plan.batches.iter().map(|batch| batch.core.as_str()).collect();
    assert_eq!(batch_cores, ["fceumm", "gambatte", "snes9x"]);
    assert_eq!(n3ds_plan.batches[2].games.len(), 1);
    assert_eq!(n3ds_plan.batches[2].games[0].title_id, 0x0004_0000_0F40_0000);
    assert_eq!(n3ds_plan.game_count(), 4);
}

#[test]
fn skips_duplicate_title_ids_across_same_and_mixed_cores() {
    let manifest = manifest_with(300_000, &[0x11; 32], 400_000, &[0x44; 32]);
    let id_a = 0x0004_0000_0F12_0000;
    let id_b = 0x0004_0000_0F13_0000;
    let id_c = 0x0004_0000_0F14_0000;
    let installed = vec![
        wrapper(id_a, "gambatte", 1, "First Copy"),
        wrapper(id_a, "gambatte", 1, "Duplicate Same Core"),
        wrapper(id_a, "fceumm", 1, "Duplicate Other Core"),
        wrapper(id_b, "gambatte", 3, "Up To Date Copy"),
        wrapper(id_b, "gambatte", 1, "Stale Duplicate After Current"),
        wrapper(id_c, "fceumm", 1, "Unique Entry"),
    ];

    let plan = CoreUpdatePlan::build(&installed, &manifest, true);
    assert_eq!(plan.batches.len(), 2);
    assert_eq!(plan.batches[0].core, "fceumm");
    assert_eq!(plan.batches[0].games.len(), 1);
    assert_eq!(plan.batches[0].games[0].title_id, id_c);

    assert_eq!(plan.batches[1].core, "gambatte");
    assert_eq!(plan.batches[1].games.len(), 1);
    assert_eq!(plan.batches[1].games[0].title_id, id_a);
    assert_eq!(plan.batches[1].games[0].short_name, "First Copy");
}

#[test]
fn deduplicates_title_ids_preferring_highest_core_ver_to_prevent_downgrades() {
    let manifest = manifest_with(300_000, &[0x11; 32], 400_000, &[0x44; 32]);
    let id_current = 0x0004_0000_0F15_0000;
    let id_newer = 0x0004_0000_0F16_0000;
    let id_upgrade = 0x0004_0000_0F17_0000;
    let installed = vec![
        wrapper(id_current, "gambatte", 1, "Stale Before Current"),
        wrapper(id_current, "gambatte", 3, "Current Copy"),
        wrapper(id_newer, "gambatte", 1, "Stale Before Newer"),
        wrapper(id_newer, "gambatte", 5, "Newer Copy"),
        wrapper(id_upgrade, "gambatte", 1, "Older Duplicate"),
        wrapper(id_upgrade, "gambatte", 2, "Higher Duplicate"),
    ];

    let plan = CoreUpdatePlan::build(&installed, &manifest, true);
    assert_eq!(plan.batches.len(), 1);
    assert_eq!(plan.batches[0].games.len(), 1);
    assert_eq!(plan.batches[0].games[0].title_id, id_upgrade);
    assert_eq!(plan.batches[0].games[0].core_ver, 2);
    assert_eq!(plan.batches[0].games[0].short_name, "Higher Duplicate");
}

struct CountingRead {
    bytes: Vec<u8>,
    reported_size: u64,
    reads: Arc<AtomicUsize>,
    stop_after_reads: Option<(usize, Arc<AtomicBool>)>,
    fail_on_read: Option<io::ErrorKind>,
}

impl FileRead for CountingRead {
    fn size(&self) -> u64 {
        self.reported_size
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(kind) = self.fail_on_read {
            return Err(io::Error::from(kind));
        }
        if let Some((limit, ref flag)) = self.stop_after_reads
            && count >= limit
        {
            flag.store(true, Ordering::SeqCst);
        }
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let rest = self.bytes.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        Ok(take)
    }
}

struct StubFs {
    file: Arc<std::sync::Mutex<Option<CountingRead>>>,
    entry_size: u64,
    is_folder: bool,
    stat_error: Option<io::ErrorKind>,
}

impl Fs for StubFs {
    fn stat(&self, _path: &str) -> io::Result<Entry> {
        if let Some(kind) = self.stat_error {
            return Err(io::Error::from(kind));
        }
        Ok(Entry {
            name: "gambatte.kct".to_string(),
            is_folder: self.is_folder,
            size: self.entry_size,
            mtime: None,
            is_hidden: false,
        })
    }

    fn list(&self, _path: &str, _each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn open(&self, _path: &str) -> io::Result<Box<dyn FileRead>> {
        self.file
            .lock()
            .unwrap()
            .take()
            .map(|reader| Box::new(reader) as Box<dyn FileRead>)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn create(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn append(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn mkdir(&self, _path: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn remove_file(&self, _path: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn remove_dir(&self, _path: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn rename(&self, _from: &str, _to: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn space(&self) -> io::Result<Space> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[test]
fn verifies_cached_kct_streaming_length_sha256_and_missing_files() {
    let (root, fs) = temp_fs("verify-cache");
    // Multi-chunk payload spanning several 4 KiB reads.
    let payload: Vec<u8> = (0..(CACHE_HASH_CHUNK * 3 + 777)).map(|i| ((i * 31) % 251) as u8).collect();
    let digest: [u8; 32] = Sha256::digest(&payload).into();
    let manifest = manifest_with(payload.len() as u64, &digest, 400_000, &[0x44; 32]);
    let entry = manifest.core("gambatte").unwrap();
    let never = || false;

    // Missing cache file returns Ok(false).
    assert_eq!(verify_cached_kct(&fs, "/cache/gambatte.kct", entry, &never), Ok(false));

    // Folder at cache path returns Ok(false).
    std::fs::create_dir_all(root.join("cache/folder.kct")).unwrap();
    assert_eq!(verify_cached_kct(&fs, "/cache/folder.kct", entry, &never), Ok(false));

    // Exact match returns Ok(true).
    std::fs::write(root.join("cache/gambatte.kct"), &payload).unwrap();
    assert_eq!(verify_cached_kct(&fs, "/cache/gambatte.kct", entry, &never), Ok(true));

    // Single flipped byte returns Ok(false).
    let mut bad_byte = payload.clone();
    bad_byte[CACHE_HASH_CHUNK + 12] ^= 0x80;
    std::fs::write(root.join("cache/tampered.kct"), &bad_byte).unwrap();
    assert_eq!(verify_cached_kct(&fs, "/cache/tampered.kct", entry, &never), Ok(false));

    // Wrong length (shorter or longer) returns Ok(false).
    std::fs::write(root.join("cache/short.kct"), &payload[..payload.len() - 1]).unwrap();
    assert_eq!(verify_cached_kct(&fs, "/cache/short.kct", entry, &never), Ok(false));
    let mut extra = payload.clone();
    extra.push(0x99);
    std::fs::write(root.join("cache/long.kct"), &extra).unwrap();
    assert_eq!(verify_cached_kct(&fs, "/cache/long.kct", entry, &never), Ok(false));

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn honors_mid_hash_cancellation_size_drift_and_io_errors() {
    let payload: Vec<u8> = (0..(CACHE_HASH_CHUNK * 4 + 123)).map(|i| (i % 199) as u8).collect();
    let digest: [u8; 32] = Sha256::digest(&payload).into();
    let manifest = manifest_with(payload.len() as u64, &digest, 400_000, &[0x44; 32]);
    let entry = manifest.core("gambatte").unwrap();

    // Stops mid-hash after the first 4 KiB chunk.
    let stop_flag = Arc::new(AtomicBool::new(false));
    let reads = Arc::new(AtomicUsize::new(0));
    let reader = CountingRead {
        bytes: payload.clone(),
        reported_size: payload.len() as u64,
        reads: reads.clone(),
        stop_after_reads: Some((1, stop_flag.clone())),
        fail_on_read: None,
    };
    let stub = StubFs {
        file: Arc::new(std::sync::Mutex::new(Some(reader))),
        entry_size: payload.len() as u64,
        is_folder: false,
        stat_error: None,
    };
    let check_stop = || stop_flag.load(Ordering::SeqCst);
    assert_eq!(verify_cached_kct(&stub, "/cache/gambatte.kct", entry, &check_stop), Err(Failure::Cancelled));
    assert_eq!(reads.load(Ordering::SeqCst), 1);

    // File truncated mid-read returns Ok(false).
    let truncated = CountingRead {
        bytes: payload[..CACHE_HASH_CHUNK].to_vec(),
        reported_size: payload.len() as u64,
        reads: Arc::new(AtomicUsize::new(0)),
        stop_after_reads: None,
        fail_on_read: None,
    };
    let stub_trunc = StubFs {
        file: Arc::new(std::sync::Mutex::new(Some(truncated))),
        entry_size: payload.len() as u64,
        is_folder: false,
        stat_error: None,
    };
    assert_eq!(verify_cached_kct(&stub_trunc, "/cache/gambatte.kct", entry, &|| false), Ok(false));

    // File grown past packed_bytes returns Ok(false).
    let mut grown_bytes = payload.clone();
    grown_bytes.push(0xAA);
    let grown = CountingRead {
        bytes: grown_bytes,
        reported_size: payload.len() as u64,
        reads: Arc::new(AtomicUsize::new(0)),
        stop_after_reads: None,
        fail_on_read: None,
    };
    let stub_grown = StubFs {
        file: Arc::new(std::sync::Mutex::new(Some(grown))),
        entry_size: payload.len() as u64,
        is_folder: false,
        stat_error: None,
    };
    assert_eq!(verify_cached_kct(&stub_grown, "/cache/gambatte.kct", entry, &|| false), Ok(false));

    // Real I/O error propagates instead of silently returning Ok(false).
    let stub_err = StubFs {
        file: Arc::new(std::sync::Mutex::new(None)),
        entry_size: 0,
        is_folder: false,
        stat_error: Some(io::ErrorKind::PermissionDenied),
    };
    assert_eq!(verify_cached_kct(&stub_err, "/cache/gambatte.kct", entry, &|| false), Err(Failure::AccessDenied));
}
