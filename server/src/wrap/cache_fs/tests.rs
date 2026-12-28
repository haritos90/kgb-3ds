use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::host::HostFs;
use crate::platform::{Entry, FileRead, FileWrite, Space};
use crate::signature::tests::{stand_in_key, stand_in_signature};
use crate::wrap::manifest::{HEADER, Manifest};

fn temp_fs(label: &str) -> (PathBuf, HostFs) {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"), PathBuf::from);
    let root = target.join("wrap-cache-fs-unit").join(label);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = HostFs::new(&root).unwrap();
    (root, fs)
}

fn sample_tsv(signed_at: u64) -> String {
    let kct_sha = "1".repeat(64);
    let code_sha = "2".repeat(64);
    let exh_sha = "3".repeat(64);
    format!(
        "{HEADER}\n\
         meta\tschema_version\t1\t0\t0\t0\t0\t\n\
         meta\tsigned_at\t{signed_at}\t0\t0\t0\t0\t\n\
         meta\tra_rev\t25c29457b6d21076e1c79d9b3b07d63945a24301\t0\t0\t0\t0\t\n\
         core\tgambatte\t{kct_sha}\t5558272\t3066034\t2\t0x0011\tpath=gambatte.kct;code_blz_bytes=3063492;code_sha256={code_sha};exheader_sha256={exh_sha};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a;license=GPL-2.0;o3ds_ok=1;systems=gb,gbc\n"
    )
}

#[test]
fn validates_cache_root_and_builds_traversal_proof_paths() {
    let cache = CoreCacheFs::new("/3ds/kgb/cores").unwrap();
    assert_eq!(cache.root(), "/3ds/kgb/cores");
    assert_eq!(CoreCacheFs::default_root(), cache);
    assert_eq!(cache.manifest_bundle_path(), "/3ds/kgb/cores/cores.index.signed");
    assert_eq!(cache.kct_path("gambatte").unwrap(), "/3ds/kgb/cores/gambatte.kct");
    assert_eq!(cache.kct_path("snes9x_2005").unwrap(), "/3ds/kgb/cores/snes9x_2005.kct");

    let bad_roots = [
        "",
        "/",
        "3ds/kgb/cores",
        "/3ds/kgb/cores/",
        "/3ds//kgb/cores",
        "/3ds/../cores",
        "/3ds/./cores",
        "/3ds/kgb/..cores",
        "/3ds/kgb/cores\0",
        "/3ds/kgb/cores\n",
        "/3ds/kgb/\u{202E}cores",
        "/3ds/kgb/\u{200F}cores",
        "/3ds/kgb/\u{2066}cores",
        "/3ds/kgb/bad\\slash",
        "/3ds/kgb/bad:colon",
    ];
    for root in bad_roots {
        assert_eq!(CoreCacheFs::new(root), Err(SyncError::InvalidPath), "{root:?}");
    }

    let long_key = "a".repeat(65);
    let bad_keys = [
        "",
        ".",
        "..",
        ".gambatte",
        "../gambatte",
        "sub/gambatte",
        "sub\\gambatte",
        "gambatte.kct",
        "Gambatte",
        "gambatte-1",
        "gambatte\0",
        "gambatte\u{202E}",
        long_key.as_str(),
    ];
    for key in bad_keys {
        assert!(!is_valid_core_key(key), "{key:?}");
        assert_eq!(cache.kct_path(key), Err(SyncError::InvalidPath), "{key:?}");
    }
}

#[test]
fn saves_and_loads_verified_manifest_and_handles_missing_or_corrupt_cache() {
    let (_dir, fs) = temp_fs("save-load");
    let cache = CoreCacheFs::default_root();
    let pubkey = stand_in_key().0;

    // Missing cache returns Ok(None) cleanly.
    assert_eq!(cache.load_cached_manifest(&fs, &pubkey), Ok(None));

    // Save signed manifest and reload verified copy.
    let tsv = sample_tsv(1_700_000_000);
    let sig = stand_in_signature(tsv.as_bytes());
    cache.save_manifest(&fs, tsv.as_bytes(), &sig).unwrap();
    let loaded = cache.load_cached_manifest(&fs, &pubkey).unwrap().unwrap();
    assert_eq!(loaded.signed_at, 1_700_000_000);
    assert_eq!(loaded.cores.len(), 1);
    assert_eq!(loaded.cores[0].key, "gambatte");

    // Wrong public key rejects cached manifest.
    let mut wrong_key = pubkey;
    wrong_key[0] ^= 0xFF;
    assert_eq!(cache.load_cached_manifest(&fs, &wrong_key), Err(SyncError::BadSignature));

    // Tampered bundle rejects cached manifest.
    let mut tampered = sig.clone();
    tampered.extend_from_slice(tsv.replace("o3ds_ok=1", "o3ds_ok=0").as_bytes());
    card::write_whole(&fs, &cache.manifest_bundle_path(), &tampered).unwrap();
    assert_eq!(cache.load_cached_manifest(&fs, &pubkey), Err(SyncError::BadSignature));

    // Oversized bundle is rejected before allocation via cap.
    let oversized = vec![b'x'; MAX_MANIFEST_BUNDLE_BYTES + 1];
    card::write_whole(&fs, &cache.manifest_bundle_path(), &oversized).unwrap();
    assert_eq!(cache.load_cached_manifest(&fs, &pubkey), Err(SyncError::TooLarge));

    // Truncated bundle fails signature check; empty TSV fails InvalidManifest.
    card::write_whole(&fs, &cache.manifest_bundle_path(), &[0u8; MANIFEST_SIG_BYTES - 1]).unwrap();
    assert_eq!(cache.load_cached_manifest(&fs, &pubkey), Err(SyncError::BadSignature));
    card::write_whole(&fs, &cache.manifest_bundle_path(), &sig).unwrap();
    assert_eq!(cache.load_cached_manifest(&fs, &pubkey), Err(SyncError::InvalidManifest));

    // Directory standing where bundle belongs reports InvalidManifest safely.
    fs.remove_file(&cache.manifest_bundle_path()).unwrap();
    fs.mkdir(&cache.manifest_bundle_path()).unwrap();
    assert_eq!(cache.load_cached_manifest(&fs, &pubkey), Err(SyncError::InvalidManifest));
    assert_eq!(cache.save_manifest(&fs, tsv.as_bytes(), &sig), Err(SyncError::Io(Failure::NotAFile)));
}

struct FailOnPartFs {
    inner: HostFs,
    fail_rename: AtomicBool,
}

impl Fs for FailOnPartFs {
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
        if self.fail_rename.load(Ordering::Relaxed) && to.ends_with(MANIFEST_BUNDLE_FILE) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn save_manifest_cleans_part_file_on_write_failure_and_rejects_bad_sizes() {
    let (_dir, inner) = temp_fs("save-fail");
    let fs = FailOnPartFs { inner, fail_rename: AtomicBool::new(true) };
    let cache = CoreCacheFs::default_root();
    let tsv = sample_tsv(1_700_000_000);
    let sig = stand_in_signature(tsv.as_bytes());

    assert_eq!(cache.save_manifest(&fs, b"", &sig), Err(SyncError::InvalidManifest));
    assert_eq!(cache.save_manifest(&fs, &vec![b'a'; MAX_MANIFEST_BYTES + 1], &sig), Err(SyncError::TooLarge));
    assert_eq!(cache.save_manifest(&fs, tsv.as_bytes(), &[0u8; 63]), Err(SyncError::BadSignature));

    // Rename failure deletes the leftover part file.
    let err = cache.save_manifest(&fs, tsv.as_bytes(), &sig).unwrap_err();
    assert_eq!(err, SyncError::Io(Failure::AccessDenied));
    let part = card::part_path(&cache.manifest_bundle_path());
    assert!(fs.stat(&part).is_err(), "part file must be cleaned on failure");
}

#[test]
fn prunes_unknown_kcts_and_stale_parts_without_touching_others() {
    let (_dir, fs) = temp_fs("prune");
    let cache = CoreCacheFs::default_root();
    let manifest = Manifest::parse(&sample_tsv(1_700_000_000)).unwrap();

    // Missing cache folder returns zero cleanly.
    assert_eq!(cache.prune_unknown_kcts(&fs, &manifest).unwrap(), 0);

    card::ensure_dirs(&fs, cache.root()).unwrap();
    let write = |name: &str| card::write_whole(&fs, &format!("{}/{name}", cache.root()), b"data").unwrap();
    write("gambatte.kct");
    write("obsolete.kct");
    write("UPPER_OLD.KCT");
    write("gambatte.kct.part");
    write("snes9x.kct.kgb-part");
    write(MANIFEST_BUNDLE_FILE);
    write("notes.txt");
    fs.mkdir(&format!("{}/subdir.kct", cache.root())).unwrap();
    fs.mkdir(&format!("{}/dir.part", cache.root())).unwrap();

    let removed = cache.prune_unknown_kcts(&fs, &manifest).unwrap();
    assert_eq!(removed, 4);

    // Known KCT, manifest, notes, and subdirectories stay intact.
    assert!(fs.stat(&format!("{}/gambatte.kct", cache.root())).is_ok());
    assert!(fs.stat(&cache.manifest_bundle_path()).is_ok());
    assert!(fs.stat(&format!("{}/notes.txt", cache.root())).is_ok());
    assert!(fs.stat(&format!("{}/subdir.kct", cache.root())).unwrap().is_folder);
    assert!(fs.stat(&format!("{}/dir.part", cache.root())).unwrap().is_folder);

    // Unknown KCTs and stale part files are removed.
    assert!(fs.stat(&format!("{}/obsolete.kct", cache.root())).is_err());
    assert!(fs.stat(&format!("{}/UPPER_OLD.KCT", cache.root())).is_err());
    assert!(fs.stat(&format!("{}/gambatte.kct.part", cache.root())).is_err());
    assert!(fs.stat(&format!("{}/snes9x.kct.kgb-part", cache.root())).is_err());
}

#[test]
fn recovers_aside_manifest_and_maps_sync_errors_to_failures() {
    let (_dir, fs) = temp_fs("aside-recover");
    let cache = CoreCacheFs::default_root();
    let pubkey = stand_in_key().0;
    let tsv = sample_tsv(1_700_000_050);
    let sig = stand_in_signature(tsv.as_bytes());
    cache.save_manifest(&fs, tsv.as_bytes(), &sig).unwrap();

    // Simulate a cut swap leaving the manifest set aside.
    let aside = card::aside_path(&cache.manifest_bundle_path());
    fs.rename(&cache.manifest_bundle_path(), &aside).unwrap();
    let loaded = cache.load_cached_manifest(&fs, &pubkey).unwrap().unwrap();
    assert_eq!(loaded.signed_at, 1_700_000_050);

    assert_eq!(SyncError::Rollback.failure(), Failure::ListOlder);
    assert_eq!(SyncError::NeedsNewConsole.failure(), Failure::NeedsNewConsole);
    assert_eq!(SyncError::HttpStatus(404).failure(), Failure::SiteMissing);
    assert_eq!(SyncError::HttpStatus(503).failure(), Failure::SiteAnswered);
    assert_eq!(SyncError::BadSignature.to_string(), Failure::PublishedSignatureWrong.key());
}

struct SlashListingFs {
    inner: HostFs,
}

impl Fs for SlashListingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        let injected =
            Entry { name: "subdir/keep.kct".into(), is_folder: false, size: 4, mtime: None, is_hidden: false };
        if !each(injected) {
            return Ok(());
        }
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
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn prune_ignores_slash_entry_names_and_non_kct_part_files() {
    let (_dir, inner) = temp_fs("prune-strict");
    let fs = SlashListingFs { inner };
    let cache = CoreCacheFs::default_root();
    let manifest = Manifest::parse(&sample_tsv(1_700_000_000)).unwrap();

    card::ensure_dirs(&fs, &format!("{}/subdir", cache.root())).unwrap();
    let nested = format!("{}/subdir/keep.kct", cache.root());
    let notes_part = format!("{}/notes.txt.part", cache.root());
    let manifest_part = card::part_path(&cache.manifest_bundle_path());
    card::write_whole(&fs, &nested, b"keep").unwrap();
    card::write_whole(&fs, &notes_part, b"keep").unwrap();
    card::write_whole(&fs, &manifest_part, b"keep").unwrap();

    let removed = cache.prune_unknown_kcts(&fs, &manifest).unwrap();
    assert_eq!(removed, 0);
    assert!(fs.stat(&nested).is_ok(), "nested file must never be deleted");
    assert!(fs.stat(&notes_part).is_ok(), "unrelated .part must stay intact");
    assert!(fs.stat(&manifest_part).is_ok(), "manifest part must stay intact");
}
