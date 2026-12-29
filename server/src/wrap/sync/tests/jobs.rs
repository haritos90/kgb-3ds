use std::collections::HashSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::super::jobs::{
    BuildWrapperRequest, CoreSource, CoreUpdateOptions, EMU_PREFS_PATH, RemoveWrapperRequest, install_wrapper_job,
    load_prefs, run_core_updates, uninstall_wrapper_to_target,
};
use super::{BASE_URL, MockFetcher, build_fixture, manifest_row, signed_manifest, temp_fs, test_state, test_sync};
use crate::emu::prefs::LaunchTarget;
use crate::failure::Failure;
use crate::host::HostSystem;
use crate::lock::LockExt;
use crate::platform::{Fs, InstallMode, InstallSink, Installs, Media, Package, Title, Titles};
use crate::state::{Finished, JobEnd, Kind, State, Subject};
use crate::wrap::cia::unsigned_cert_chain;
use crate::wrap::install::GameOutcome;
use crate::wrap::updates::InstalledWrapper;
use crate::wrap::{allocate_title_id, is_safe_title_id};

const ROM_GB: &str = "/roms/gb/Starlight Harbor.gb";
const ROM_GB_TWO: &str = "/roms/gb/Harbor Nights.gb";
const ROM_SNES: &str = "/roms/snes/Lantern Quest.sfc";
const SAVE_GB: &str = "/retroarch/cores/savefiles/Gambatte/Starlight Harbor.srm";

fn seed_rom(root: &std::path::Path, rel: &str, bytes: &[u8]) {
    let full = root.join(rel.trim_start_matches('/'));
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(full, bytes).unwrap();
}

fn finished_jobs(state: &State) -> Vec<(Kind, Subject, u64, u64, JobEnd)> {
    state
        .finished()
        .into_iter()
        .filter_map(|item| match item {
            Finished::Job(done) => Some((done.job.kind, done.job.subject, done.done, done.total, done.end)),
            Finished::Install(_) => None,
        })
        .collect()
}

struct ObserveSystem {
    inner: HostSystem,
    state: Arc<State>,
    saw_writing: Arc<AtomicBool>,
    cancel_after_install: Option<usize>,
    installs_done: AtomicUsize,
}

impl ObserveSystem {
    fn new(state: Arc<State>) -> ObserveSystem {
        ObserveSystem {
            inner: HostSystem::default(),
            state,
            saw_writing: Arc::new(AtomicBool::new(false)),
            cancel_after_install: None,
            installs_done: AtomicUsize::new(0),
        }
    }
}

impl Titles for ObserveSystem {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.inner.own_title()
    }

    fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
        self.inner.titles(reads_names)
    }

    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        if self.state.is_writing() {
            self.saw_writing.store(true, Ordering::SeqCst);
        }
        self.inner.delete_title(id, media)
    }

    fn forget_titles(&self) {
        self.inner.forget_titles();
    }
}

struct ObservingSink {
    inner: Box<dyn InstallSink>,
    state: Arc<State>,
    saw_writing: Arc<AtomicBool>,
    cancel_now: bool,
}

impl InstallSink for ObservingSink {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        if self.state.is_writing() {
            self.saw_writing.store(true, Ordering::SeqCst);
        }
        self.inner.write(data)
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        let res = self.inner.finish();
        if self.cancel_now {
            self.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
        }
        res
    }

    fn cancel(self: Box<Self>) {
        self.inner.cancel();
    }
}

impl Installs for ObserveSystem {
    fn begin_install(
        &self,
        package: Package,
        title_id: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>> {
        if self.state.is_writing() {
            self.saw_writing.store(true, Ordering::SeqCst);
        }
        let n = self.installs_done.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel_now = self.cancel_after_install == Some(n);
        let inner = self.inner.begin_install(package, title_id, media, mode)?;
        Ok(Box::new(ObservingSink {
            inner,
            state: self.state.clone(),
            saw_writing: self.saw_writing.clone(),
            cancel_now,
        }))
    }
}

#[test]
fn uninstall_wrapper_removes_only_title_keeps_rom_and_save_and_updates_prefs() {
    let (root, fs) = temp_fs("jobs-uninstall");
    seed_rom(&root, ROM_GB, b"GB-ROM");
    seed_rom(&root, SAVE_GB, b"SAVE-BYTES");
    let state = test_state();
    let system = ObserveSystem::new(state.clone());
    let id = 0x0004_0000_0F12_3400;
    let mut sink = system.inner.begin_install(Package::Cia, id, Media::Sd, InstallMode::Replace).unwrap();
    sink.write(&vec![0u8; 2048]).unwrap();
    sink.finish().unwrap();

    let req = RemoveWrapperRequest {
        title_id: id,
        media: Media::Sd,
        size: 2048,
        name: "Starlight Harbor".into(),
        rom_path: ROM_GB.into(),
        target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    };
    let prefs = uninstall_wrapper_to_target(&fs, &system, &state, &req).unwrap();
    assert!(system.saw_writing.load(Ordering::SeqCst), "is_writing must hold during delete");
    assert!(system.inner.titles(false).unwrap().is_empty(), "wrapper title deleted");
    assert_eq!(system.inner.forgotten.load(Ordering::Relaxed), 1, "titles refreshed");
    assert_eq!(std::fs::read(root.join(ROM_GB.trim_start_matches('/'))).unwrap(), b"GB-ROM");
    assert_eq!(std::fs::read(root.join(SAVE_GB.trim_start_matches('/'))).unwrap(), b"SAVE-BYTES");
    assert_eq!(prefs.game(ROM_GB), Some(&LaunchTarget::RomFolder { core: Some("gambatte".into()) }));
    assert_eq!(load_prefs(&fs).game(ROM_GB), Some(&LaunchTarget::RomFolder { core: Some("gambatte".into()) }));
    assert_eq!(
        finished_jobs(&state),
        [(Kind::Uninstall, Subject::Title("Starlight Harbor".into()), 2048, 2048, JobEnd::Done)]
    );

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn install_wrapper_streams_progress_allocates_id_and_reuses_id_on_core_switch() {
    let (root, fs) = temp_fs("jobs-install-switch");
    seed_rom(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let system = ObserveSystem::new(state.clone());
    let sync = test_sync();
    let chain = unsigned_cert_chain();

    let gambatte = build_fixture("gambatte", 1, false, 4096);
    let gearboy = build_fixture("gearboy", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(
        1_800_000_000,
        &[
            manifest_row("gambatte", &gambatte, "gambatte.kct", true),
            manifest_row("gearboy", &gearboy, "gearboy.kct", true),
        ],
    );
    let fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/gambatte.kct"), gambatte.bytes.clone()),
        (format!("{BASE_URL}/gearboy.kct"), gearboy.bytes.clone()),
    ]);
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };

    let first_req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight Harbor".into(),
        long_name: "Starlight Harbor".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: None,
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &chain,
    };
    let expected_id = allocate_title_id("gambatte", ROM_GB, &HashSet::new()).unwrap();
    let first = install_wrapper_job(&fs, &system, &system, &state, &first_req, Some(&source)).unwrap();
    assert!(system.saw_writing.load(Ordering::SeqCst));
    assert_eq!(first.installed.title_id, expected_id);
    assert!(is_safe_title_id(first.installed.title_id));
    assert_eq!(*system.inner.install_modes.locked(), [InstallMode::Replace]);
    assert_eq!(first.prefs.game(ROM_GB), Some(&LaunchTarget::HomeIcon { core: Some("gambatte".into()) }));
    assert_eq!(system.inner.forgotten.load(Ordering::Relaxed), 1);

    let jobs = finished_jobs(&state);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].0, Kind::Install);
    assert_eq!(jobs[0].2, first.installed.total_bytes);
    assert_eq!(jobs[0].3, first.installed.total_bytes);
    assert_eq!(jobs[0].4, JobEnd::Done);

    // Zero temp `.cia` files remain anywhere on SD.
    let mut cia_found = false;
    for entry in std::fs::read_dir(&root).unwrap().flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "cia") {
            cia_found = true;
        }
    }
    assert!(!cia_found);

    // Switching core reuses Title ID with Overwrite.
    let switch_req = BuildWrapperRequest { core_key: "gearboy", existing_title_id: Some(expected_id), ..first_req };
    let switched = install_wrapper_job(&fs, &system, &system, &state, &switch_req, Some(&source)).unwrap();
    assert_eq!(switched.installed.title_id, expected_id);
    assert_eq!(switched.installed.version, 2);
    assert_eq!(*system.inner.install_modes.locked(), [InstallMode::Replace, InstallMode::Overwrite]);
    assert_eq!(load_prefs(&fs).game(ROM_GB), Some(&LaunchTarget::HomeIcon { core: Some("gearboy".into()) }));

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn install_wrapper_fails_cleanly_when_template_missing_without_opening_am() {
    let (root, fs) = temp_fs("jobs-missing-kct");
    seed_rom(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let system = ObserveSystem::new(state.clone());
    let chain = unsigned_cert_chain();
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
        cert_chain: &chain,
    };

    let err = install_wrapper_job(&fs, &system, &system, &state, &req, None).unwrap_err();
    assert_eq!(err.failure, Failure::CoreMissing);
    assert!(!err.titles_changed);
    assert!(system.inner.install_modes.locked().is_empty(), "AM must never open without template");
    assert!(fs.stat(EMU_PREFS_PATH).is_err(), "prefs unchanged on missing template");
    let jobs = finished_jobs(&state);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].4, JobEnd::Failed(Failure::CoreMissing.into()));

    std::fs::remove_dir_all(&root).ok();
}

struct CancellingFetcher {
    state: Arc<State>,
}

impl super::CoreFetcher for CancellingFetcher {
    fn fetch_small(&self, _: &str, _: usize, _: super::StopCheck<'_>) -> Result<Vec<u8>, super::SyncError> {
        Err(super::SyncError::HttpStatus(404))
    }

    fn stream_to_writer(
        &self,
        _: &str,
        _: u64,
        _: &mut dyn io::Write,
        _: super::StopCheck<'_>,
    ) -> Result<u64, super::SyncError> {
        self.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
        Err(super::SyncError::Cancelled)
    }
}

#[test]
fn install_wrapper_honors_transfer_cancellation_without_saving_prefs() {
    let (root, fs) = temp_fs("jobs-cancel-install");
    seed_rom(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let system = ObserveSystem::new(state.clone());
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gambatte = build_fixture("gambatte", 1, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gambatte, "gambatte.kct", true)]);

    let fetcher = CancellingFetcher { state: state.clone() };
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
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
        cert_chain: &chain,
    };

    let err = install_wrapper_job(&fs, &system, &system, &state, &req, Some(&source)).unwrap_err();
    assert_eq!(err.failure, Failure::Cancelled);
    assert!(!err.titles_changed);
    assert!(system.inner.install_modes.locked().is_empty());
    assert!(fs.stat(EMU_PREFS_PATH).is_err());
    let jobs = finished_jobs(&state);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].4, JobEnd::Cancelled);

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn run_core_updates_downloads_each_template_once_and_overwrites_in_place() {
    let (root, fs) = temp_fs("jobs-core-updates");
    seed_rom(&root, ROM_GB, b"GB-ONE");
    seed_rom(&root, ROM_GB_TWO, b"GB-TWO");
    seed_rom(&root, ROM_SNES, b"SNES-ONE");
    let state = test_state();
    let system = ObserveSystem::new(state.clone());
    let sync = test_sync();
    let chain = unsigned_cert_chain();

    let gambatte = build_fixture("gambatte", 3, false, 4096);
    let snes = build_fixture("snes9x2010", 4, true, 4096);
    let (_, _, manifest) = signed_manifest(
        1_800_000_000,
        &[
            manifest_row("gambatte", &gambatte, "gambatte.kct", true),
            manifest_row("snes9x2010", &snes, "snes9x2010.kct", false),
        ],
    );
    let fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/gambatte.kct"), gambatte.bytes.clone()),
        (format!("{BASE_URL}/snes9x2010.kct"), snes.bytes.clone()),
    ]);

    let installed = vec![
        InstalledWrapper {
            title_id: 0x0004_0000_0F10_0100,
            core: "gambatte".into(),
            core_ver: 1,
            rom_path: ROM_GB.into(),
            short_name: "Starlight Harbor".into(),
            long_name: "Starlight Harbor".into(),
            publisher: "Game Boy".into(),
            icon_rgb8: None,
        },
        InstalledWrapper {
            title_id: 0x0004_0000_0F10_0200,
            core: "gambatte".into(),
            core_ver: 2,
            rom_path: ROM_GB_TWO.into(),
            short_name: "Harbor Nights".into(),
            long_name: "Harbor Nights".into(),
            publisher: "Game Boy".into(),
            icon_rgb8: None,
        },
        InstalledWrapper {
            title_id: 0x0004_0000_0F10_0300,
            core: "snes9x2010".into(),
            core_ver: 1,
            rom_path: ROM_SNES.into(),
            short_name: "Lantern Quest".into(),
            long_name: "Lantern Quest".into(),
            publisher: "Super NES".into(),
            icon_rgb8: None,
        },
    ];

    let options = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: true, job_name: "Core updates" };
    let report = run_core_updates(
        &fs,
        &system,
        &system,
        &state,
        &CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher },
        &installed,
        &options,
    )
    .unwrap();
    assert_eq!((report.updated, report.failed, report.cancelled), (3, 0, 0));
    assert_eq!(fetcher.call_count(), 2, "each core template fetches once");
    assert_eq!(
        *system.inner.install_modes.locked(),
        [InstallMode::Overwrite, InstallMode::Overwrite, InstallMode::Overwrite]
    );
    assert_eq!(system.inner.forgotten.load(Ordering::Relaxed), 1);
    assert_eq!(finished_jobs(&state), [(Kind::Install, Subject::Title("Core updates".into()), 3, 3, JobEnd::Done)]);

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn run_core_updates_honors_cancellation_between_games_and_skips_n3ds_on_o3ds() {
    let (root, fs) = temp_fs("jobs-core-updates-cancel");
    seed_rom(&root, ROM_GB, b"GB-ONE");
    seed_rom(&root, ROM_GB_TWO, b"GB-TWO");
    seed_rom(&root, ROM_SNES, b"SNES-ONE");
    let state = test_state();
    let mut system = ObserveSystem::new(state.clone());
    system.cancel_after_install = Some(1);
    let sync = test_sync();
    let chain = unsigned_cert_chain();

    let gambatte = build_fixture("gambatte", 3, false, 4096);
    let snes = build_fixture("snes9x2010", 4, true, 4096);
    let (_, _, manifest) = signed_manifest(
        1_800_000_000,
        &[
            manifest_row("gambatte", &gambatte, "gambatte.kct", true),
            manifest_row("snes9x2010", &snes, "snes9x2010.kct", false),
        ],
    );
    let fetcher = MockFetcher::new(vec![
        (format!("{BASE_URL}/gambatte.kct"), gambatte.bytes.clone()),
        (format!("{BASE_URL}/snes9x2010.kct"), snes.bytes.clone()),
    ]);

    let installed = vec![
        InstalledWrapper {
            title_id: 0x0004_0000_0F20_0100,
            core: "gambatte".into(),
            core_ver: 1,
            rom_path: ROM_GB.into(),
            short_name: "Starlight Harbor".into(),
            long_name: "Starlight Harbor".into(),
            publisher: "Game Boy".into(),
            icon_rgb8: None,
        },
        InstalledWrapper {
            title_id: 0x0004_0000_0F20_0200,
            core: "gambatte".into(),
            core_ver: 1,
            rom_path: ROM_GB_TWO.into(),
            short_name: "Harbor Nights".into(),
            long_name: "Harbor Nights".into(),
            publisher: "Game Boy".into(),
            icon_rgb8: None,
        },
        InstalledWrapper {
            title_id: 0x0004_0000_0F20_0300,
            core: "snes9x2010".into(),
            core_ver: 1,
            rom_path: ROM_SNES.into(),
            short_name: "Lantern Quest".into(),
            long_name: "Lantern Quest".into(),
            publisher: "Super NES".into(),
            icon_rgb8: None,
        },
    ];

    // On Old 3DS, snes9x2010 skips and second GB cancels cleanly.
    let options = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };
    let report = run_core_updates(
        &fs,
        &system,
        &system,
        &state,
        &CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher },
        &installed,
        &options,
    )
    .unwrap();
    assert_eq!((report.updated, report.failed, report.cancelled), (1, 0, 1));
    assert_eq!(report.batches.len(), 1);
    assert_eq!(report.batches[0].results[1].outcome, GameOutcome::SkippedCancelled);
    assert_eq!(fetcher.call_count(), 1);
    assert_eq!(system.inner.forgotten.load(Ordering::Relaxed), 1);
    assert_eq!(
        finished_jobs(&state),
        [(Kind::Install, Subject::Title("Core updates".into()), 1, 2, JobEnd::Cancelled)]
    );

    std::fs::remove_dir_all(&root).ok();
}
