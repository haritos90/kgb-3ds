use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::super::jobs::{
    BuildWrapperRequest, CoreSource, CoreUpdateOptions, EMU_PREFS_PATH, RemoveWrapperRequest, install_wrapper_job,
    install_wrapper_with_certs, run_core_updates, save_prefs, uninstall_wrapper_to_target,
};
use super::{
    BASE_URL, MockFetcher, build_fixture, manifest_row, seed_live_wrappers, signed_manifest, temp_fs, test_state,
    test_sync,
};
use crate::emu::prefs::{LaunchTarget, MAX_GAME_OVERRIDES, Prefs};
use crate::failure::Failure;
use crate::host::HostSystem;
use crate::lock::LockExt;
use crate::platform::{FileRead, Fs, InstallMode, Installs, Media, Package, Runner, Starts, Title, Titles};
use crate::state::{Finished, Job, JobEnd, Kind, Reach, Subject};
use crate::wrap::cia::unsigned_cert_chain;
use crate::wrap::updates::InstalledWrapper;

const ROM_GB: &str = "/roms/gb/Starlight Harbor.gb";
const RETAIL_ID: u64 = 0x0004_0000_0005_5D00;
const RETAIL_TWO_ID: u64 = 0x0004_0000_0012_6300;
const RED_VIPER_ID: u64 = 0x0004_0000_0FE7_CB00;
const RETROARCH_ID: u64 = 0x0004_0000_0BAC_0000;
const DSIWARE_ID: u64 = 0x0004_8004_484E_4741;
const TWILIGHT_ID: u64 = 0x0004_8004_5352_4C41;
const SAFE_WRAPPER_ID: u64 = 0x0004_0000_0F12_3400;
const THIRD_PARTY_FWD_ID: u64 = 0x0004_0000_00AA_BB00;

fn seed_file(root: &std::path::Path, rel: &str, bytes: &[u8]) {
    let full = root.join(rel.trim_start_matches('/'));
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(full, bytes).unwrap();
}

fn install_dummy(host: &HostSystem, id: u64, media: Media) {
    let mut sink = host.begin_install(Package::Cia, id, media, InstallMode::Replace).unwrap();
    sink.write(&vec![0u8; 1024]).unwrap();
    sink.finish().unwrap();
}

fn has_title(host: &HostSystem, id: u64) -> bool {
    host.titles(false).unwrap().iter().any(|title| title.id == id)
}

#[test]
fn uninstall_and_install_reject_retail_emulators_retroarch_and_dsiware() {
    let (root, fs) = temp_fs("jobs-p0-guards");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();

    let protected = [
        (RETAIL_ID, Media::Sd),
        (RETAIL_TWO_ID, Media::Sd),
        (RED_VIPER_ID, Media::Sd),
        (RETROARCH_ID, Media::Sd),
        (DSIWARE_ID, Media::Nand),
        (TWILIGHT_ID, Media::Nand),
    ];
    for (id, media) in protected {
        install_dummy(&host, id, media);
        let req = RemoveWrapperRequest {
            title_id: id,
            media,
            size: 1024,
            name: "Protected".into(),
            rom_path: ROM_GB.into(),
            target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
        };
        let err = uninstall_wrapper_to_target(&fs, &host, &state, &req).unwrap_err();
        assert_eq!(err.failure, Failure::InvalidTitleId, "id={id:016X}");
        assert!(!err.titles_changed);
        assert!(has_title(&host, id), "id={id:016X} must stay installed");
    }

    // Absent title is also rejected without calling delete.
    let absent_req = RemoveWrapperRequest {
        title_id: SAFE_WRAPPER_ID,
        media: Media::Sd,
        size: 1024,
        name: "Missing".into(),
        rom_path: ROM_GB.into(),
        target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    };
    let err = uninstall_wrapper_to_target(&fs, &host, &state, &absent_req).unwrap_err();
    assert_eq!(err.failure, Failure::UnknownTitle);

    // install_wrapper_job rejects retail existing_title_id before opening AM.
    let sync = test_sync();
    let gambatte = build_fixture("gambatte", 1, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gambatte, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), gambatte.bytes.clone())]);
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let chain = unsigned_cert_chain();
    let req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight Harbor".into(),
        long_name: "Starlight Harbor".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: Some(RETAIL_TWO_ID),
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &chain,
    };
    let before_count = host.titles(false).unwrap().len();
    let err = install_wrapper_job(&fs, &host, &host, &state, &req, Some(&source)).unwrap_err();
    assert_eq!(err.failure, Failure::InvalidTitleId);
    assert!(!err.titles_changed);
    assert!(has_title(&host, RETAIL_TWO_ID), "retail title must stay present");
    assert_eq!(host.titles(false).unwrap().len(), before_count, "AM must not install duplicate");

    std::fs::remove_dir_all(&root).ok();
}

struct StubTitles {
    titles: Mutex<Vec<Title>>,
    deleted: Mutex<Vec<u64>>,
}

impl Titles for StubTitles {
    fn own_title(&self) -> Option<(u64, Media)> {
        None
    }

    fn titles(&self, _: bool) -> io::Result<Vec<Title>> {
        Ok(self.titles.locked().clone())
    }

    fn delete_title(&self, id: u64, _: Media) -> io::Result<()> {
        self.deleted.locked().push(id);
        self.titles.locked().retain(|title| title.id != id);
        Ok(())
    }
}

#[test]
fn third_party_forwarder_requires_verified_matching_sd_rom() {
    let (root, fs) = temp_fs("jobs-third-party-fwd");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();

    let make_title = |path: &str, is_there: Option<bool>| Title {
        id: THIRD_PARTY_FWD_ID,
        name: "Forwarder".into(),
        media: Some(Media::Sd),
        size: 1024,
        starts: Some(Arc::new(Starts { path: path.into(), code: String::new(), runner: Runner::Card, is_there })),
        ..Title::default()
    };

    // Unchecked (is_there == None) and mismatched ROM path are rejected.
    for title in [make_title(ROM_GB, None), make_title("/roms/gb/Other.gb", Some(true))] {
        let stub = StubTitles { titles: Mutex::new(vec![title]), deleted: Mutex::new(Vec::new()) };
        let req = RemoveWrapperRequest {
            title_id: THIRD_PARTY_FWD_ID,
            media: Media::Sd,
            size: 1024,
            name: "Forwarder".into(),
            rom_path: ROM_GB.into(),
            target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
        };
        let err = uninstall_wrapper_to_target(&fs, &stub, &state, &req).unwrap_err();
        assert_eq!(err.failure, Failure::InvalidTitleId);
        assert!(stub.deleted.locked().is_empty());
    }

    // Verified matching ROM forwarder succeeds.
    let stub = StubTitles { titles: Mutex::new(vec![make_title(ROM_GB, Some(true))]), deleted: Mutex::new(Vec::new()) };
    let req = RemoveWrapperRequest {
        title_id: THIRD_PARTY_FWD_ID,
        media: Media::Sd,
        size: 1024,
        name: "Forwarder".into(),
        rom_path: ROM_GB.into(),
        target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    };
    uninstall_wrapper_to_target(&fs, &stub, &state, &req).unwrap();
    assert_eq!(*stub.deleted.locked(), [THIRD_PARTY_FWD_ID]);

    std::fs::remove_dir_all(&root).ok();
}

struct ReadOnlyFs<'a>(&'a dyn Fs);

impl Fs for ReadOnlyFs<'_> {
    fn stat(&self, path: &str) -> io::Result<crate::platform::Entry> {
        self.0.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(crate::platform::Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }

    fn create(&self, _: &str, _: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only"))
    }

    fn append(&self, _: &str, _: Option<u64>) -> io::Result<Box<dyn crate::platform::FileWrite>> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "read-only"))
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }

    fn space(&self) -> io::Result<crate::platform::Space> {
        self.0.space()
    }
}

#[test]
fn uninstall_validates_rom_and_prefs_capacity_before_deleting_and_flags_am_change() {
    let (root, fs) = temp_fs("jobs-p1-1-prechecks");
    let state = test_state();
    let host = HostSystem::default();
    install_dummy(&host, SAFE_WRAPPER_ID, Media::Sd);

    // Invalid empty rom_path fails before delete_title.
    let bad_path = RemoveWrapperRequest {
        title_id: SAFE_WRAPPER_ID,
        media: Media::Sd,
        size: 1024,
        name: "Starlight Harbor".into(),
        rom_path: String::new(),
        target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    };
    let err = uninstall_wrapper_to_target(&fs, &host, &state, &bad_path).unwrap_err();
    assert_eq!(err.failure, Failure::InvalidPath);
    assert!(!err.titles_changed);
    assert!(has_title(&host, SAFE_WRAPPER_ID));

    // Missing ROM file fails before delete_title.
    let missing_rom = RemoveWrapperRequest { rom_path: ROM_GB.into(), ..bad_path.clone() };
    let err = uninstall_wrapper_to_target(&fs, &host, &state, &missing_rom).unwrap_err();
    assert_eq!(err.failure, Failure::NotFound);
    assert!(!err.titles_changed);
    assert!(has_title(&host, SAFE_WRAPPER_ID));

    // Full emu.ini (512 games) fails before delete_title.
    seed_file(&root, ROM_GB, b"GB-ROM");
    let mut full = Prefs::default();
    for i in 0..MAX_GAME_OVERRIDES {
        assert!(full.set_game(&format!("/roms/gb/g{i:03}.gb"), LaunchTarget::RomFolder { core: None }));
    }
    save_prefs(&fs, &full).unwrap();
    let err = uninstall_wrapper_to_target(&fs, &host, &state, &missing_rom).unwrap_err();
    assert_eq!(err.failure, Failure::InvalidRequest);
    assert!(!err.titles_changed);
    assert!(has_title(&host, SAFE_WRAPPER_ID));

    // When emu.ini save fails after delete_title, titles_changed is true.
    std::fs::remove_file(root.join(EMU_PREFS_PATH.trim_start_matches('/'))).unwrap();
    let ro = ReadOnlyFs(&fs);
    let err = uninstall_wrapper_to_target(&ro, &host, &state, &missing_rom).unwrap_err();
    assert!(err.titles_changed, "AM mutated so caller must refresh titles");
    assert!(!has_title(&host, SAFE_WRAPPER_ID));

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn deferred_cert_loader_skips_certs_on_missing_kct_o3ds_and_active_sweep() {
    let (root, fs) = temp_fs("jobs-p2-3-certs");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let called = AtomicBool::new(false);

    let req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight Harbor".into(),
        long_name: "Starlight Harbor".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: None,
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &[],
    };

    // Missing KCT never invokes cert loader.
    let err = install_wrapper_with_certs(&fs, &host, &host, &state, &req, None, || {
        called.store(true, Ordering::SeqCst);
        Ok(unsigned_cert_chain())
    })
    .unwrap_err();
    assert_eq!(err.failure, Failure::CoreMissing);
    assert!(!called.load(Ordering::SeqCst), "certs.db must not open when kct missing");

    // Active ticket sweep rejects before cert loader with SweepRunning.
    let sweep = state.begin(Job::new(Kind::Delete, Subject::UnusedTickets), 1, Reach::Anywhere);
    let err = install_wrapper_with_certs(&fs, &host, &host, &state, &req, None, || {
        called.store(true, Ordering::SeqCst);
        Ok(unsigned_cert_chain())
    })
    .unwrap_err();
    assert_eq!(err.failure, Failure::SweepRunning);
    assert!(!called.load(Ordering::SeqCst));
    sweep.end(JobEnd::Done);

    // New-3DS-only KCT on Old 3DS rejects before cert loader.
    let n3ds_kct = build_fixture("gambatte", 1, true, 4096);
    seed_file(&root, "/3ds/kgb/cores/gambatte.kct", &n3ds_kct.bytes);
    let err = install_wrapper_with_certs(&fs, &host, &host, &state, &req, None, || {
        called.store(true, Ordering::SeqCst);
        Ok(unsigned_cert_chain())
    })
    .unwrap_err();
    assert_eq!(err.failure, Failure::NeedsNewConsole);
    assert!(!called.load(Ordering::SeqCst), "certs.db must not open on o3ds mismatch");

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn run_core_updates_advances_item_progress_on_batch_fetch_failure() {
    let (root, fs) = temp_fs("jobs-p2-5-progress");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gambatte = build_fixture("gambatte", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gambatte, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(Vec::new());
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let installed = vec![
        InstalledWrapper {
            title_id: 0x0004_0000_0F01_0000,
            core: "gambatte".into(),
            core_ver: 1,
            rom_path: ROM_GB.into(),
            short_name: "One".into(),
            long_name: "One".into(),
            publisher: "Game Boy".into(),
            icon_rgb8: None,
        },
        InstalledWrapper {
            title_id: 0x0004_0000_0F01_0100,
            core: "gambatte".into(),
            core_ver: 1,
            rom_path: ROM_GB.into(),
            short_name: "Two".into(),
            long_name: "Two".into(),
            publisher: "Game Boy".into(),
            icon_rgb8: None,
        },
    ];
    seed_live_wrappers(&host, &installed);
    let opts = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };
    let report = run_core_updates(&fs, &host, &host, &state, &source, &installed, &opts).unwrap();
    assert_eq!(report.failed, 2);
    let done_jobs: Vec<_> = state
        .finished()
        .into_iter()
        .filter_map(|item| match item {
            Finished::Job(done) => Some((done.done, done.total)),
            Finished::Install(_) => None,
        })
        .collect();
    assert_eq!(done_jobs, [(2, 2)], "batch failure must still account for processed items");

    std::fs::remove_dir_all(&root).ok();
}
