//! Regression tests for job races, item-count flags, and validation.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::super::jobs::{
    BuildWrapperRequest, CoreSource, CoreTemplateSource, CoreUpdateOptions, RemoveWrapperRequest,
    install_wrapper_with_source, run_core_updates, uninstall_wrapper_to_target,
};
use super::{
    BASE_URL, CoreFetcher, MockFetcher, StopRef, SyncError, build_fixture, live_wrapper_title, manifest_row,
    never_stop, seed_live_wrappers, signed_manifest, temp_fs, test_state, test_sync,
};
use crate::emu::prefs::LaunchTarget;
use crate::failure::Failure;
use crate::host::HostSystem;
use crate::lock::LockExt;
use crate::platform::{Media, Title, Titles};
use crate::state::{Job, JobEnd, Kind, Reach, State, Subject};
use crate::titles::{self, Removal};
use crate::wrap::cia::unsigned_cert_chain;
use crate::wrap::install::{WrapHooks, open_manifest_kct};
use crate::wrap::updates::InstalledWrapper;

const ROM_GB: &str = "/roms/gb/Starlight Harbor.gb";

fn seed_file(root: &std::path::Path, rel: &str, bytes: &[u8]) {
    let full = root.join(rel.trim_start_matches('/'));
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(full, bytes).unwrap();
}

fn wrapper(id: u64, core: &str, core_ver: u16, rom_path: &str, name: &str) -> InstalledWrapper {
    InstalledWrapper {
        title_id: id,
        core: core.into(),
        core_ver,
        rom_path: rom_path.into(),
        short_name: name.into(),
        long_name: name.into(),
        publisher: "Game Boy".into(),
        icon_rgb8: None,
    }
}

/// Fetcher that tries uninstalling a wrapper mid-batch.
struct RacingUninstallFetcher<'a> {
    inner: MockFetcher,
    host: &'a HostSystem,
    state: &'a Arc<State>,
    target_id: u64,
    uninstall_result: std::sync::Mutex<Vec<Option<Failure>>>,
}

impl CoreFetcher for RacingUninstallFetcher<'_> {
    fn fetch_small(&self, url: &str, max: usize, stop: StopRef<'_>) -> Result<Vec<u8>, SyncError> {
        self.inner.fetch_small(url, max, stop)
    }

    fn stream_to_writer(
        &self,
        url: &str,
        max: u64,
        out: &mut dyn io::Write,
        stop: StopRef<'_>,
    ) -> Result<u64, SyncError> {
        let part = Removal { id: self.target_id, media: Media::Sd, size: 1024, name: "Starlight".into() };
        let res = titles::uninstall(self.host, self.state, "Starlight", &[part]);
        self.uninstall_result.locked().push(res.err().and_then(|err| Failure::carried(&err)));
        self.inner.stream_to_writer(url, max, out, stop)
    }
}

#[test]
fn titles_uninstall_cannot_race_with_core_updates_or_resurrect_wrapper() {
    let (root, fs) = temp_fs("jobs-race-uninstall");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);
    let item = wrapper(0x0004_0000_0F41_0100, "gambatte", 1, ROM_GB, "Starlight");
    seed_live_wrappers(&host, std::slice::from_ref(&item));
    let opts = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };

    // Queued install blocks batch update, install, and wrapper uninstall.
    let queued = state.begin(Job::new(Kind::Queued, Subject::Name("queued.cia".into())), 1, Reach::Anywhere);
    let plain = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), gb.bytes.clone())]);
    let plain_src = CoreSource { sync: &sync, manifest: &manifest, fetcher: &plain };
    assert_eq!(
        run_core_updates(&fs, &host, &host, &state, &plain_src, std::slice::from_ref(&item), &opts).unwrap_err(),
        Failure::AlreadyRunning
    );
    let remove_req = RemoveWrapperRequest {
        title_id: item.title_id,
        media: Media::Sd,
        size: 1024,
        name: "Starlight".into(),
        rom_path: ROM_GB.into(),
        target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    };
    assert_eq!(
        uninstall_wrapper_to_target(&fs, &host, &state, &remove_req).unwrap_err().failure,
        Failure::AlreadyRunning
    );
    queued.end(JobEnd::Done);

    // Concurrent titles::uninstall is refused while run_core_updates runs.
    let racing = RacingUninstallFetcher {
        inner: MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), gb.bytes.clone())]),
        host: &host,
        state: &state,
        target_id: item.title_id,
        uninstall_result: std::sync::Mutex::new(Vec::new()),
    };
    let race_src = CoreSource { sync: &sync, manifest: &manifest, fetcher: &racing };
    let report = run_core_updates(&fs, &host, &host, &state, &race_src, std::slice::from_ref(&item), &opts).unwrap();
    assert_eq!(report.updated, 1);
    assert_eq!(*racing.uninstall_result.locked(), [Some(Failure::AlreadyRunning)]);

    // After titles::uninstall deletes the wrapper, batch update skips it.
    let part = Removal { id: item.title_id, media: Media::Sd, size: 1024, name: "Starlight".into() };
    titles::uninstall(&host, &state, "Starlight", &[part]).unwrap();
    host.install_modes.locked().clear();
    let report = run_core_updates(&fs, &host, &host, &state, &plain_src, std::slice::from_ref(&item), &opts).unwrap();
    assert_eq!((report.updated, report.failed, report.cancelled), (0, 0, 0));
    assert!(host.install_modes.locked().is_empty());
    assert!(host.titles(false).unwrap().iter().all(|title| title.id != item.title_id));
    std::fs::remove_dir_all(&root).ok();
}

/// Captures `counts_items` and call count when `titles()` runs.
struct ObservingTitles<'a> {
    inner: &'a HostSystem,
    state: &'a State,
    calls: AtomicUsize,
    saw_counts_items: AtomicBool,
    saw_active_job: AtomicBool,
}

impl Titles for ObservingTitles<'_> {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.inner.own_title()
    }

    fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.state.with_transfers(|list| {
            if let Some(transfer) = list.first() {
                self.saw_active_job.store(true, Ordering::Relaxed);
                self.saw_counts_items.store(transfer.counts_items(), Ordering::Relaxed);
            }
        });
        self.inner.titles(reads_names)
    }

    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        self.inner.delete_title(id, media)
    }
}

#[test]
fn counts_items_and_uninstall_titles_read_happen_inside_job_window() {
    let (root, fs) = temp_fs("jobs-window-flags");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);
    let item = wrapper(0x0004_0000_0F42_0100, "gambatte", 1, ROM_GB, "Starlight");
    host.add_title(live_wrapper_title(&item));

    // run_core_updates sets counts_items before calling titles.titles(false).
    let observer = ObservingTitles {
        inner: &host,
        state: &state,
        calls: AtomicUsize::new(0),
        saw_counts_items: AtomicBool::new(false),
        saw_active_job: AtomicBool::new(false),
    };
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), gb.bytes)]);
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let opts = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };
    let report = run_core_updates(&fs, &host, &observer, &state, &source, std::slice::from_ref(&item), &opts).unwrap();
    assert_eq!(report.updated, 1);
    assert!(observer.saw_counts_items.load(Ordering::Relaxed));

    // uninstall_wrapper_to_target reads titles inside the exclusive job window.
    let uninstall_obs = ObservingTitles {
        inner: &host,
        state: &state,
        calls: AtomicUsize::new(0),
        saw_counts_items: AtomicBool::new(false),
        saw_active_job: AtomicBool::new(false),
    };
    let busy = state.begin(Job::new(Kind::Install, Subject::Title("Busy".into())), 1, Reach::Anywhere);
    let remove_req = RemoveWrapperRequest {
        title_id: item.title_id,
        media: Media::Sd,
        size: 1024,
        name: "Starlight".into(),
        rom_path: ROM_GB.into(),
        target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    };
    assert_eq!(
        uninstall_wrapper_to_target(&fs, &uninstall_obs, &state, &remove_req).unwrap_err().failure,
        Failure::AlreadyRunning
    );
    assert_eq!(uninstall_obs.calls.load(Ordering::Relaxed), 0, "conflict rejects before listing titles");
    busy.end(JobEnd::Done);

    uninstall_wrapper_to_target(&fs, &uninstall_obs, &state, &remove_req).unwrap();
    assert!(uninstall_obs.saw_active_job.load(Ordering::Relaxed));
    assert_eq!(uninstall_obs.calls.load(Ordering::Relaxed), 1);
    std::fs::remove_dir_all(&root).ok();
}

struct TestHooks;

impl WrapHooks for TestHooks {
    fn is_stopped(&self) -> bool {
        false
    }

    fn stop_ref(&self) -> StopRef<'_> {
        StopRef::Fn(&never_stop)
    }
}

#[test]
fn install_closing_short_circuits_and_manifest_kct_checks_all_fields() {
    let (root, fs) = temp_fs("jobs-closing-and-verify");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);

    // Closing short-circuits install_wrapper_with_source before begin_unless.
    let busy = state.begin(Job::new(Kind::Install, Subject::Title("Busy".into())), 1, Reach::Anywhere);
    state.begin_closing();
    let finished_before = state.finished().len();
    let req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight".into(),
        long_name: "Starlight".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: None,
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &chain,
    };
    let fetcher = MockFetcher::new(Vec::new());
    let src = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let err = install_wrapper_with_source(&fs, &host, &host, &state, &req, &CoreTemplateSource::Manifest(&src), || {
        Ok(chain.clone())
    })
    .unwrap_err();
    assert_eq!(err.failure, Failure::Cancelled);
    assert_eq!(state.finished().len(), finished_before);
    busy.end(JobEnd::Done);

    // open_manifest_kct rejects mismatched manifest metadata on cache hit.
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    seed_file(&root, &kct_path, &gb.bytes);
    let mut bad_entry = manifest.core("gambatte").unwrap().clone();
    bad_entry.license = "MIT".into();
    let err = open_manifest_kct(&fs, &kct_path, &bad_entry, false, &TestHooks).err().unwrap();
    assert_eq!(err, Failure::HashMismatch);
    let mut bad_code_hash = manifest.core("gambatte").unwrap().clone();
    bad_code_hash.code_sha256[0] ^= 0xFF;
    let err = open_manifest_kct(&fs, &kct_path, &bad_code_hash, false, &TestHooks).err().unwrap();
    assert_eq!(err, Failure::HashMismatch);
    assert!(open_manifest_kct(&fs, &kct_path, manifest.core("gambatte").unwrap(), false, &TestHooks).is_ok());
    std::fs::remove_dir_all(&root).ok();
}
